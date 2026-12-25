//! What the daemon does for its clients, with every part in this process.

use super::*;
use zp_ipc::IpcError;
use zp_ipc::backup::{fetch_backup, send_backup};
use zp_ipc::proto::{Domain as D, new_item};

const PASSWORD: &str = "correct horse battery staple";
const TOTP_URI: &str =
    "otpauth://totp/Example:alice?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Example";

struct Fixture {
    front: Front,
    _dir: tempfile::TempDir,
}

fn fixture(key_store: KeyStoreChoice) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    Fixture {
        front: Front::local(dir.path().join("test.zpvault"), key_store, None),
        _dir: dir,
    }
}

fn peer(role: Role) -> Peer {
    Peer {
        process: PeerProcess::UNKNOWN,
        role,
    }
}

/// A program of its own, by its process number.
fn program(role: Role, pid: u32, name: &str) -> Peer {
    Peer {
        process: PeerProcess {
            pid: Some(pid),
            started: Some(u64::from(pid) + 1000),
            executable: Some(name.into()),
        },
        role,
    }
}

impl Fixture {
    /// A vault daemon whose hardware key store is `agent`.
    fn with_agent(agent: &Arc<crate::port::testing::FakeAgent>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let port: Arc<dyn crate::port::KeyAgentPort> = agent.clone();
        Self {
            front: Front::local(
                dir.path().join("test.zpvault"),
                KeyStoreChoice::Platform,
                Some(port),
            ),
            _dir: dir,
        }
    }

    fn call_from(&self, peer: &Peer, request: request::Body) -> Reply {
        match self.front.handle(peer, request) {
            response::Body::Error(error) => Err(error),
            reply => Ok(reply),
        }
    }

    fn code_from(&self, peer: &Peer, request: request::Body) -> ErrorCode {
        let error = self.call_from(peer, request).expect_err("an error");
        ErrorCode::try_from(error.code).unwrap()
    }

    /// Confirms with the master password, on a device without a key store.
    fn check(&self) {
        self.call(check(PASSWORD)).unwrap();
    }

    /// Has the user confirm the extension; the token of its browser.
    fn admit_browser(&self, peer: &Peer) -> Vec<u8> {
        let checked = |ticket: Vec<u8>| match self
            .call_from(peer, bridge_check(&[], true, &ticket))
            .unwrap()
        {
            response::Body::BridgeChecked(checked) => checked,
            _ => panic!("not an answer to the check"),
        };
        let first = checked(Vec::new());
        if first.ticket.is_empty() {
            return first.token.clone();
        }
        assert!(self.status().bridge_waits);
        self.call(bridge_admit(true, PASSWORD)).unwrap();
        checked(first.ticket.clone()).token.clone()
    }

    fn call_as(&self, role: Role, request: request::Body) -> Reply {
        match self.front.handle(&peer(role), request) {
            response::Body::Error(error) => Err(error),
            reply => Ok(reply),
        }
    }

    fn call(&self, request: request::Body) -> Reply {
        self.call_as(Role::Ui, request)
    }

    fn code(&self, request: request::Body) -> ErrorCode {
        let error = self.call(request).expect_err("an error");
        ErrorCode::try_from(error.code).unwrap()
    }

    fn create(&self) {
        self.call(request::Body::CreateVault(proto::CreateVault {
            master_password: PASSWORD.into(),
            without_hardware: false,
            device_name: String::new(),
        }))
        .unwrap();
    }

    fn status(&self) -> proto::StatusReply {
        match self.call(request::Body::Status(proto::Status {})).unwrap() {
            response::Body::Status(status) => status,
            _ => panic!("not a status"),
        }
    }

    fn unlocked(&self, domain: D) -> bool {
        self.status()
            .domains
            .iter()
            .any(|status| status.domain == domain as i32 && status.unlocked)
    }

    fn lock(&self) {
        self.call(request::Body::Lock(proto::Lock { domain: None }))
            .unwrap();
    }

    fn unlock(&self, domain: D, password: &str) -> Reply {
        self.call(request::Body::Unlock(proto::Unlock {
            domain: domain as i32,
            master_password: password.into(),
        }))
    }

    fn add(&self, content: new_item::Content) -> Vec<u8> {
        let request = request::Body::AddItem(proto::AddItem {
            item: Some(proto::NewItem {
                content: Some(content),
            }),
        });
        match self.call(request).unwrap() {
            response::Body::ItemAdded(added) => added.item_id,
            _ => panic!("not added"),
        }
    }

    fn list(&self, domain: D, query: &str) -> Vec<proto::ItemSummary> {
        let request = request::Body::ListItems(proto::ListItems {
            domain: domain as i32,
            query: query.into(),
        });
        match self.call(request).unwrap() {
            response::Body::Items(items) => items.items,
            _ => panic!("not a list"),
        }
    }
}

fn login(title: &str, password: &str) -> new_item::Content {
    new_item::Content::Login(proto::Login {
        title: title.into(),
        username: "alice".into(),
        password: password.into(),
        urls: vec!["https://example.com".into()],
        notes: String::new(),
    })
}

fn check(password: &str) -> request::Body {
    request::Body::Check(proto::Check {
        master_password: password.into(),
    })
}

fn bridge_check(token: &[u8], ask: bool, ticket: &[u8]) -> request::Body {
    request::Body::BridgeCheck(proto::BridgeCheck {
        token: token.to_vec(),
        ask,
        ticket: ticket.to_vec(),
    })
}

fn bridge_admit(admit: bool, password: &str) -> request::Body {
    request::Body::BridgeAdmit(proto::BridgeAdmit {
        admit,
        master_password: password.into(),
    })
}

fn get(id: &[u8]) -> request::Body {
    request::Body::GetItem(proto::GetItem {
        item_id: id.to_vec(),
    })
}

#[test]
fn a_vault_is_created_used_locked_and_unlocked() {
    let fixture = fixture(KeyStoreChoice::InsecureSoftware);
    assert!(!fixture.status().vault_exists);
    assert_eq!(fixture.code(get(&[0; 16])), ErrorCode::NoVault);

    fixture.create();
    let status = fixture.status();
    assert!(status.vault_exists);
    assert_eq!(status.vault_id.len(), 16);
    assert!(status.domains.iter().all(|d| d.available && d.unlocked));
    assert_eq!(
        fixture.code(request::Body::CreateVault(proto::CreateVault {
            master_password: PASSWORD.into(),
            without_hardware: false,
            device_name: String::new(),
        })),
        ErrorCode::VaultExists
    );

    let bank = fixture.add(login("Bank", "hunter2-hunter2"));
    fixture.add(login("Airline", "another-password"));
    fixture.add(new_item::Content::Note(proto::Note {
        title: "Wi-Fi".into(),
        body: "the passphrase".into(),
    }));
    let titles: Vec<String> = fixture
        .list(D::Password, "")
        .into_iter()
        .map(|item| item.title)
        .collect();
    assert_eq!(titles, ["Airline", "Bank", "Wi-Fi"]);
    assert_eq!(fixture.list(D::Password, "bank").len(), 1);

    match fixture.call(get(&bank)).unwrap() {
        response::Body::Item(item) => match item.content {
            Some(proto::item::Content::Login(login)) => {
                assert_eq!(login.password, "hunter2-hunter2");
            }
            _ => panic!("not a login"),
        },
        _ => panic!("not an item"),
    }

    // Locked: nothing can be read, and the error names the domain.
    fixture.lock();
    assert!(!fixture.unlocked(D::Password));
    let error = fixture.call(get(&bank)).err().unwrap();
    assert_eq!(error.code, ErrorCode::Locked as i32);
    assert_eq!(error.domain, Some(D::Password as i32));
    assert_eq!(
        fixture
            .unlock(D::Password, "not the password")
            .err()
            .unwrap()
            .code,
        ErrorCode::WrongPassword as i32
    );
    fixture.unlock(D::Password, PASSWORD).unwrap();
    assert!(fixture.unlocked(D::Password));
    // The password does not open the other domains.
    assert!(!fixture.unlocked(D::Totp));
    fixture.call(get(&bank)).unwrap();

    // Update and delete.
    fixture
        .call(request::Body::UpdateItem(proto::UpdateItem {
            item_id: bank.clone(),
            item: Some(proto::NewItem {
                content: Some(login("Bank", "a-new-password")),
            }),
        }))
        .unwrap();
    fixture
        .call(request::Body::DeleteItem(proto::DeleteItem {
            item_id: bank.clone(),
        }))
        .unwrap();
    assert_eq!(fixture.code(get(&bank)), ErrorCode::ItemNotFound);
}

#[test]
fn totp_codes_come_out_but_the_seed_does_not() {
    let fixture = fixture(KeyStoreChoice::InsecureSoftware);
    fixture.create();
    let id = fixture.add(new_item::Content::Totp(proto::NewTotp {
        otpauth_uri: TOTP_URI.into(),
        login_id: None,
    }));
    match fixture
        .call(request::Body::TotpCode(proto::TotpCode {
            item_id: id.clone(),
        }))
        .unwrap()
    {
        response::Body::TotpCode(code) => {
            assert_eq!(code.code.len(), 6);
            assert!((1..=30).contains(&code.seconds_remaining));
        }
        _ => panic!("not a code"),
    }
    match fixture.call(get(&id)).unwrap() {
        response::Body::Item(item) => {
            assert!(matches!(
                item.content,
                Some(proto::item::Content::Totp(ref info)) if info.issuer == "Example"
            ));
        }
        _ => panic!("not an item"),
    }
    assert_eq!(fixture.list(D::Totp, "").len(), 1);

    // After locking, the hardware-bound domain opens without the master
    // password (the software key store asks for nothing).
    fixture.lock();
    assert_eq!(
        fixture.code(request::Body::TotpCode(proto::TotpCode {
            item_id: id.clone()
        })),
        ErrorCode::Locked
    );
    fixture.unlock(D::Totp, "").unwrap();
    assert!(fixture.unlocked(D::Totp));
    assert!(!fixture.unlocked(D::Password));

    let bad = new_item::Content::Totp(proto::NewTotp {
        otpauth_uri: "not a uri".into(),
        login_id: None,
    });
    let request = request::Body::AddItem(proto::AddItem {
        item: Some(proto::NewItem { content: Some(bad) }),
    });
    assert_eq!(fixture.code(request), ErrorCode::InvalidInput);
}

#[test]
fn without_a_key_store_the_hardware_domains_do_not_exist() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    let status = fixture.status();
    let available: Vec<bool> = status.domains.iter().map(|d| d.available).collect();
    assert_eq!(available, [true, false, false]);
    assert_eq!(
        fixture.unlock(D::Totp, "").err().unwrap().code,
        ErrorCode::DomainUnavailable as i32
    );
    let totp = new_item::Content::Totp(proto::NewTotp {
        otpauth_uri: TOTP_URI.into(),
        login_id: None,
    });
    let request = request::Body::AddItem(proto::AddItem {
        item: Some(proto::NewItem {
            content: Some(totp),
        }),
    });
    assert_eq!(fixture.code(request), ErrorCode::DomainUnavailable);
}

#[test]
fn the_recovery_kit_needs_every_domain_and_restores_access() {
    let fixture = fixture(KeyStoreChoice::InsecureSoftware);
    fixture.create();
    let id = fixture.add(login("Bank", "hunter2-hunter2"));
    fixture.lock();
    fixture.unlock(D::Password, PASSWORD).unwrap();
    let kit = request::Body::CreateRecoveryKit(proto::CreateRecoveryKit { replace: false });
    // The user confirms it, which opens the other domains only for this.
    let recovery_key = match fixture.call(kit.clone()).unwrap() {
        response::Body::RecoveryKit(kit) => kit.recovery_key.clone(),
        _ => panic!("not a kit"),
    };
    assert!(!fixture.unlocked(D::Totp) && !fixture.unlocked(D::Passkey));
    assert!(fixture.status().has_recovery_kit);
    assert_eq!(fixture.code(kit), ErrorCode::RecoveryKitExists);

    let recover = |key: &str| {
        request::Body::RecoverVault(proto::RecoverVault {
            recovery_key: key.into(),
            new_master_password: "an entirely different passphrase".into(),
        })
    };
    assert_eq!(fixture.code(recover("garbage")), ErrorCode::InvalidInput);
    fixture.call(recover(&recovery_key)).unwrap();
    fixture.lock();
    assert_eq!(
        fixture.unlock(D::Password, PASSWORD).err().unwrap().code,
        ErrorCode::WrongPassword as i32
    );
    fixture
        .unlock(D::Password, "an entirely different passphrase")
        .unwrap();
    fixture.call(get(&id)).unwrap();
}

fn make_kit(fixture: &Fixture) -> String {
    if !fixture.status().domains[1].available {
        fixture.check();
    }
    let kit = request::Body::CreateRecoveryKit(proto::CreateRecoveryKit { replace: true });
    match fixture.call(kit).unwrap() {
        response::Body::RecoveryKit(kit) => kit.recovery_key.clone(),
        _ => panic!("not a kit"),
    }
}

fn recovery_status(fixture: &Fixture) -> proto::RecoveryStatusReply {
    let request = request::Body::RecoveryStatus(proto::RecoveryStatus {});
    match fixture.call(request).unwrap() {
        response::Body::RecoveryStatus(status) => status,
        _ => panic!("not a recovery status"),
    }
}

fn fetch(fixture: &Fixture) -> zp_ipc::backup::FetchedBackup {
    fetch_backup(|body| fixture.call(body).map_err(IpcError::Remote)).unwrap()
}

fn send(fixture: &Fixture, file: &[u8]) {
    send_backup(file, |body| fixture.call(body).map_err(IpcError::Remote)).unwrap();
}

fn open_backup(key: &str) -> request::Body {
    request::Body::OpenBackup(proto::OpenBackup {
        recovery_key: key.into(),
    })
}

fn restore_backup(key: &str) -> request::Body {
    request::Body::RestoreBackup(proto::RestoreBackup {
        recovery_key: key.into(),
        new_master_password: "an entirely different passphrase".into(),
        device_name: "The new computer".into(),
        without_hardware: false,
    })
}

#[test]
fn a_backup_restores_the_vault_on_another_device() {
    let old = fixture(KeyStoreChoice::InsecureSoftware);
    assert_eq!(
        old.code(request::Body::RecoveryStatus(proto::RecoveryStatus {})),
        ErrorCode::NoVault
    );
    old.create();
    let id = old.add(login("Bank", "hunter2-hunter2"));
    old.add(new_item::Content::Totp(proto::NewTotp {
        otpauth_uri: TOTP_URI.into(),
        login_id: None,
    }));
    // More than one part, so that the parts are put together in order.
    for index in 0..20 {
        old.add(new_item::Content::Note(proto::Note {
            title: format!("Note {index}"),
            body: "long ".repeat(12_000),
        }));
    }

    // Without a kit there is nothing to seal a backup to.
    let none = recovery_status(&old);
    assert_eq!((none.kit, none.backup_state.len()), (None, 0));
    assert_eq!(
        old.code(request::Body::MakeBackup(proto::MakeBackup {})),
        ErrorCode::NoRecoveryKit
    );
    let key = make_kit(&old);
    // Making a backup needs no unlocked domain.
    old.lock();
    let status = recovery_status(&old);
    assert!(status.kit.unwrap().usable);
    assert!(status.not_covered.is_empty());
    let backup = fetch(&old);
    assert_eq!(backup.state, status.backup_state);
    assert_eq!(backup.left_out, 0);
    assert!(backup.file.len() > proto::BACKUP_CHUNK);

    let new = fixture(KeyStoreChoice::InsecureSoftware);
    assert_eq!(new.code(open_backup(&key)), ErrorCode::BadRequest);
    send(&new, &backup.file);
    let other = fixture(KeyStoreChoice::None);
    other.create();
    let other_key = make_kit(&other);
    assert_eq!(
        new.code(open_backup(&other_key)),
        ErrorCode::BackupNotOpened
    );
    assert_eq!(new.code(open_backup("garbage")), ErrorCode::InvalidInput);
    // The file is still there for the right key.
    let contents = match new.call(open_backup(&key)).unwrap() {
        response::Body::BackupContents(contents) => contents,
        _ => panic!("not the contents"),
    };
    assert_eq!(contents.vault_id, old.status().vault_id);
    assert_eq!(contents.device_id, old.status().device_id);
    let items = |domain: D| {
        contents
            .domains
            .iter()
            .find(|entry| entry.domain == domain as i32)
            .map_or(0, |entry| entry.items)
    };
    assert_eq!((items(D::Password), items(D::Totp)), (21, 1));
    assert!(!new.status().vault_exists, "looking restores nothing");

    new.call(restore_backup(&key)).unwrap();
    // Nobody is asked again right after, and the file is gone.
    assert!(new.unlocked(D::Password) && new.unlocked(D::Totp));
    assert_eq!(new.code(open_backup(&key)), ErrorCode::BadRequest);
    assert_eq!(new.list(D::Password, "").len(), 21);
    new.call(get(&id)).unwrap();
    // The paper stays good for the backups of this device.
    assert!(recovery_status(&new).kit.unwrap().usable);
    let again = fetch(&new);
    send(&other, &again.file);
    other.call(open_backup(&key)).unwrap();
    // Never over a vault.
    assert_eq!(other.code(restore_backup(&key)), ErrorCode::VaultExists);
}

#[test]
fn parts_of_a_backup_come_in_order() {
    let fixture = fixture(KeyStoreChoice::None);
    let put = |offset: u64, data: &[u8]| {
        request::Body::PutBackup(proto::PutBackup {
            offset,
            data: data.to_vec(),
        })
    };
    assert_eq!(fixture.code(put(4, b"late")), ErrorCode::BadRequest);
    fixture.call(put(0, b"ZPBA")).unwrap();
    assert_eq!(fixture.code(put(5, b"gap")), ErrorCode::BadRequest);
    fixture.call(put(4, b"CKUP")).unwrap();
    // A new start drops what was there.
    fixture.call(put(0, b"something else")).unwrap();
    let key = zp_crypto::RecoveryKey::generate().unwrap().to_code();
    assert_eq!(fixture.code(open_backup(&key)), ErrorCode::NotABackup);
    assert_eq!(
        fixture.code(put(0, &vec![0; proto::BACKUP_CHUNK + 1])),
        ErrorCode::BadRequest
    );

    fixture.create();
    make_kit(&fixture);
    let read = |backup_id: Vec<u8>, offset: u64| {
        request::Body::ReadBackup(proto::ReadBackup { backup_id, offset })
    };
    assert_eq!(fixture.code(read(vec![1; 16], 0)), ErrorCode::BadRequest);
    let made = match fixture
        .call(request::Body::MakeBackup(proto::MakeBackup {}))
        .unwrap()
    {
        response::Body::BackupMade(made) => made,
        _ => panic!("no backup"),
    };
    assert_eq!(fixture.code(read(vec![1; 16], 0)), ErrorCode::BadRequest);
    assert_eq!(
        fixture.code(read(made.backup_id.clone(), made.length + 1)),
        ErrorCode::BadRequest
    );
    fixture.call(read(made.backup_id.clone(), 0)).unwrap();
    // Fetched once.
    assert_eq!(fixture.code(read(made.backup_id, 0)), ErrorCode::BadRequest);
}

#[test]
fn only_the_user_interface_handles_backups() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    for role in [Role::Bridge, Role::Broker, Role::Sync, Role::KeyAgent] {
        for request in [
            request::Body::RecoveryStatus(proto::RecoveryStatus {}),
            request::Body::MakeBackup(proto::MakeBackup {}),
            request::Body::ReadBackup(proto::ReadBackup::default()),
            request::Body::PutBackup(proto::PutBackup::default()),
            open_backup(""),
            restore_backup(""),
            request::Body::ResetMasterPassword(proto::ResetMasterPassword::default()),
        ] {
            let error = fixture.call_as(role, request).err().unwrap();
            assert_eq!(error.code, ErrorCode::Denied as i32, "{role:?}");
        }
    }
}

#[test]
fn a_forgotten_master_password_is_set_anew() {
    let fixture = fixture(KeyStoreChoice::InsecureSoftware);
    fixture.create();
    let id = fixture.add(login("Bank", "hunter2-hunter2"));
    let key = make_kit(&fixture);
    let before = fixture.status();
    fixture.lock();
    let reset = |key: &str, password: &str| {
        request::Body::ResetMasterPassword(proto::ResetMasterPassword {
            recovery_key: key.into(),
            new_master_password: password.into(),
        })
    };
    let other = zp_crypto::RecoveryKey::generate().unwrap().to_code();
    let new = "an entirely different passphrase";
    assert_eq!(fixture.code(reset("garbage", new)), ErrorCode::InvalidInput);
    assert_eq!(
        fixture.code(reset(&other, new)),
        ErrorCode::WrongRecoveryKey
    );
    assert_eq!(fixture.code(reset(&key, "short")), ErrorCode::WeakPassword);
    assert!(!fixture.unlocked(D::Password));

    fixture.call(reset(&key, new)).unwrap();
    assert!(fixture.unlocked(D::Password));
    // The recovery key opens every domain, but only this one was asked for.
    assert!(!fixture.unlocked(D::Totp));
    fixture.call(get(&id)).unwrap();
    // The same device, with its other domains.
    assert_eq!(fixture.status().device_id, before.device_id);
    fixture.unlock(D::Totp, "").unwrap();
    fixture.lock();
    assert!(fixture.unlock(D::Password, PASSWORD).is_err());
    fixture.unlock(D::Password, new).unwrap();
    // The kit is still the one on paper.
    fixture.call(reset(&key, PASSWORD)).unwrap();
}

#[test]
fn the_master_password_can_be_changed() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    let change = |current: &str| {
        request::Body::ChangeMasterPassword(proto::ChangeMasterPassword {
            current: current.into(),
            new: "an entirely different passphrase".into(),
        })
    };
    assert_eq!(fixture.code(change("wrong")), ErrorCode::WrongPassword);
    fixture.call(change(PASSWORD)).unwrap();
    fixture.lock();
    assert!(fixture.unlock(D::Password, PASSWORD).is_err());
    fixture
        .unlock(D::Password, "an entirely different passphrase")
        .unwrap();
    let weak = request::Body::ChangeMasterPassword(proto::ChangeMasterPassword {
        current: "an entirely different passphrase".into(),
        new: "short".into(),
    });
    assert_eq!(fixture.code(weak), ErrorCode::WeakPassword);
}

#[test]
fn devices_are_listed_and_this_device_cannot_be_revoked() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    let devices = match fixture
        .call(request::Body::ListDevices(proto::ListDevices {}))
        .unwrap()
    {
        response::Body::Devices(devices) => devices.devices,
        _ => panic!("not devices"),
    };
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].state, proto::DeviceState::ThisDevice as i32);
    assert_eq!(devices[0].device_id, fixture.status().device_id);
    let revoke = |id: Vec<u8>| {
        request::Body::RevokeDevice(proto::RevokeDevice {
            device_id: id,
            even_without_keys: false,
        })
    };
    assert_eq!(
        fixture.code(revoke(devices[0].device_id.clone())),
        ErrorCode::DeviceNotFound
    );
    let unknown = vec![9; devices[0].device_id.len()];
    assert_eq!(fixture.code(revoke(unknown)), ErrorCode::DeviceNotFound);
    assert_eq!(fixture.code(revoke(vec![1, 2, 3])), ErrorCode::BadRequest);
}

#[test]
fn only_a_user_interface_may_do_more_than_ask_for_the_status() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    let id = fixture.add(login("Bank", "hunter2-hunter2"));
    for role in [Role::Bridge, Role::Broker, Role::Sync] {
        fixture
            .call_as(role, request::Body::Status(proto::Status {}))
            .unwrap();
        for request in [
            get(&id),
            request::Body::ListItems(proto::ListItems {
                domain: D::Password as i32,
                query: String::new(),
            }),
            request::Body::Lock(proto::Lock { domain: None }),
            request::Body::Shutdown(proto::Shutdown {}),
        ] {
            let error = fixture.call_as(role, request).err().unwrap();
            assert_eq!(error.code, ErrorCode::Denied as i32, "{role:?}");
        }
    }
    // Nothing was locked by the refused requests.
    assert!(fixture.unlocked(D::Password));
    assert!(
        fixture
            .call_as(Role::Unspecified, request::Body::Status(proto::Status {}))
            .is_err()
    );
}

#[test]
fn the_extension_bridge_gets_one_login_of_the_page_at_a_time() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    fixture.admit_browser(&peer(Role::Bridge));
    let bank = fixture.add(login("Bank", "hunter2-hunter2"));
    let other = fixture.add(new_item::Content::Login(proto::Login {
        title: "Other".into(),
        username: "bob".into(),
        password: "other password".into(),
        urls: vec!["https://other.test".into()],
        notes: String::new(),
    }));
    let find = |origin: &str| {
        request::Body::BridgeFind(proto::BridgeFind {
            origin: origin.into(),
            top_origin: String::new(),
        })
    };
    let fill = |origin: &str, id: &[u8]| {
        request::Body::BridgeFill(proto::BridgeFill {
            origin: origin.into(),
            top_origin: String::new(),
            item_id: id.to_vec(),
        })
    };

    let response::Body::BridgeLogins(found) = fixture
        .call_as(Role::Bridge, find("https://www.example.com"))
        .unwrap()
    else {
        panic!("not logins");
    };
    assert_eq!(found.logins.len(), 1);
    assert_eq!(found.logins[0].item_id, bank);
    assert!(!found.logins[0].exact);

    let response::Body::BridgeCredential(credential) = fixture
        .call_as(Role::Bridge, fill("https://example.com", &bank))
        .unwrap()
    else {
        panic!("not a credential");
    };
    assert_eq!(credential.password, "hunter2-hunter2");
    // Another site's login, a downgrade to http, a malformed origin.
    let code = |reply: Reply| ErrorCode::try_from(reply.err().unwrap().code).unwrap();
    assert_eq!(
        code(fixture.call_as(Role::Bridge, fill("https://example.com", &other))),
        ErrorCode::Denied
    );
    assert_eq!(
        code(fixture.call_as(Role::Bridge, fill("http://example.com", &bank))),
        ErrorCode::Denied
    );
    assert_eq!(
        code(fixture.call_as(Role::Bridge, find("example.com"))),
        ErrorCode::BadRequest
    );
    // In a frame of another site: nothing is offered or handed out; in a
    // frame of the same site, as on the page itself.
    let framed = request::Body::BridgeFind(proto::BridgeFind {
        origin: "https://example.com".into(),
        top_origin: "https://evil.test".into(),
    });
    let response::Body::BridgeLogins(none) = fixture.call_as(Role::Bridge, framed).unwrap() else {
        panic!("not logins");
    };
    assert!(none.logins.is_empty());
    let framed_fill = |top: &str| {
        request::Body::BridgeFill(proto::BridgeFill {
            origin: "https://example.com".into(),
            item_id: bank.clone(),
            top_origin: top.into(),
        })
    };
    assert_eq!(
        code(fixture.call_as(Role::Bridge, framed_fill("https://evil.test"))),
        ErrorCode::Denied
    );
    fixture
        .call_as(Role::Bridge, framed_fill("https://www.example.com"))
        .unwrap();
    // The bridge cannot unlock; once locked it is told so.
    assert_eq!(
        code(fixture.call_as(
            Role::Bridge,
            request::Body::Unlock(proto::Unlock {
                domain: D::Password as i32,
                master_password: PASSWORD.into(),
            })
        )),
        ErrorCode::Denied
    );
    fixture.lock();
    assert_eq!(
        code(fixture.call_as(Role::Bridge, find("https://example.com"))),
        ErrorCode::Locked
    );
    // No other role may ask what the bridge asks.
    for role in [Role::Broker, Role::Sync, Role::KeyAgent] {
        assert_eq!(
            code(fixture.call_as(role, find("https://example.com"))),
            ErrorCode::Denied,
            "{role:?}"
        );
    }
}

/// The sync daemon's view of the vault, over the real IPC, shows what the
/// vault file holds, and what it hands in is checked like any peer's data.
#[test]
fn the_sync_daemon_reads_and_writes_ops_through_the_ipc() {
    use std::sync::Arc;
    use zp_ipc::{Client, ClientPolicy, DaemonPolicy, Endpoint, RemoteOpLog, Server};
    use zp_sync::{KeyRecords, OpLog};
    use zp_vault::Store;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.zpvault");
    let service = Arc::new(Front::local(path.clone(), KeyStoreChoice::None, None));
    let ui = peer(Role::Ui);
    let created = service.handle(
        &ui,
        request::Body::CreateVault(proto::CreateVault {
            master_password: PASSWORD.into(),
            without_hardware: false,
            device_name: String::new(),
        }),
    );
    assert!(matches!(created, response::Body::Status(_)));
    for title in ["One", "Two", "Three"] {
        let added = service.handle(
            &ui,
            request::Body::AddItem(proto::AddItem {
                item: Some(proto::NewItem {
                    content: Some(login(title, "a-password")),
                }),
            }),
        );
        assert!(matches!(added, response::Body::ItemAdded(_)));
    }
    // The sync daemon works on the locked vault.
    service.lock_all();

    // This test binary plays the sync daemon.
    let this = std::env::current_exe().unwrap();
    let endpoint = Endpoint::for_vault(&path).unwrap();
    let policy = ClientPolicy::deny_all().allow(&this, Role::Sync);
    let server = Server::bind(&endpoint, policy, "test").unwrap();
    let shutdown = server.shutdown_handle();
    let serving = {
        let service = Arc::clone(&service);
        std::thread::spawn(move || server.serve(service))
    };
    let client =
        Client::connect(&endpoint, &DaemonPolicy::default().allow(&this), "syncd").unwrap();
    let mut remote = RemoteOpLog::new(client).unwrap();

    let store = Store::open(&path).unwrap();
    assert_eq!(remote.vault_id(), store.vault_id());
    assert_eq!(remote.device_id(), store.device_id());
    assert_eq!(
        remote.channel_key().public_bytes(),
        store.channel_key().unwrap().public_bytes()
    );
    let own = store.device_id();
    let vector = remote.version_vector().unwrap();
    assert_eq!(vector, store.version_vector().unwrap());
    assert_eq!(vector.get(&own), 3);
    let registry = remote.registry().unwrap();
    assert_eq!(registry.records().count(), 1);
    assert!(registry.is_active(&own));

    let ops = remote.ops_after(own, 0, 100).unwrap();
    assert_eq!(ops, store.ops_after(own, 0, 100).unwrap());
    assert_eq!(ops.len(), 3);
    assert_eq!(remote.ops_after(own, 2, 100).unwrap().len(), 1);
    assert_eq!(remote.ops_after(own, 0, 2).unwrap().len(), 2);
    assert_eq!(remote.key_records().unwrap(), KeyRecords::default());

    // Handing in what is already there changes nothing.
    let report = remote.apply(ops.clone()).unwrap();
    assert_eq!((report.applied, report.duplicates), (0, 3));
    let records: Vec<_> = registry.records().cloned().collect();
    assert!(!remote.merge_registry(records, Vec::new()).unwrap());
    assert_eq!(remote.merge_key_records(KeyRecords::default()).unwrap(), 0);

    // An op that was tampered with is refused, and nothing is stored.
    let mut forged = ops[2].clone();
    forged.body.seq = 4;
    let error = remote.apply(vec![forged]).unwrap_err();
    match error {
        zp_ipc::RemoteSyncError::Ipc(error) => {
            assert_eq!(error.code(), Some(ErrorCode::SyncRejected), "{error}");
        }
        other => panic!("unexpected error: {other}"),
    }
    assert_eq!(remote.version_vector().unwrap().get(&own), 3);

    drop(remote);
    shutdown.shutdown();
    serving.join().unwrap();
}

#[test]
fn the_sync_daemon_cannot_read_items_and_others_cannot_sync() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    let sync = || request::Body::SyncVector(proto::SyncVector {});
    fixture.call_as(Role::Sync, sync()).unwrap();
    fixture.call_as(Role::Ui, sync()).unwrap();
    for role in [Role::Bridge, Role::Broker] {
        let error = fixture.call_as(role, sync()).err().unwrap();
        assert_eq!(error.code, ErrorCode::Denied as i32);
    }
    // Malformed sync data is the sender's fault.
    let garbage = request::Body::SyncApply(proto::SyncApply { ops: vec![0xFF; 8] });
    let error = fixture.call_as(Role::Sync, garbage).err().unwrap();
    assert_eq!(error.code, ErrorCode::SyncRejected as i32);
}

#[test]
fn shutdown_locks_everything() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    fixture
        .call(request::Body::Shutdown(proto::Shutdown {}))
        .unwrap();
    assert!(!fixture.unlocked(D::Password));
}

#[test]
fn idle_domains_are_locked_by_the_tick() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    {
        let mut state = fixture.front.engine.state();
        let vault = state.vault.as_mut().unwrap();
        vault.set_auto_lock(zp_vault::AutoLock {
            password: Some(std::time::Duration::ZERO),
            hardware: None,
        });
        // `set_auto_lock` applies the timeout at once; unlock again so that
        // the tick has something to do.
        vault.unlock_password(PASSWORD).unwrap();
    }
    fixture.front.tick();
    let state = fixture.front.engine.state();
    assert!(format!("{:?}", state.vault).contains("unlocked: []"));
}

#[test]
fn every_one_time_code_through_the_bridge_asks_the_user_again() {
    use std::sync::atomic::Ordering;

    use crate::port::testing::FakeAgent;

    let dir = tempfile::tempdir().unwrap();
    let agent = Arc::new(FakeAgent::new(5));
    let port: Arc<dyn crate::port::KeyAgentPort> = agent.clone();
    let fixture = Fixture {
        front: Front::local(
            dir.path().join("test.zpvault"),
            KeyStoreChoice::Platform,
            Some(port),
        ),
        _dir: dir,
    };
    fixture.create();
    let bank = fixture.add(login("Bank", "hunter2-hunter2"));
    let other = fixture.add(new_item::Content::Login(proto::Login {
        title: "Other".into(),
        username: "bob".into(),
        password: "other password".into(),
        urls: vec!["https://example.com/other".into()],
        notes: String::new(),
    }));
    fixture.add(new_item::Content::Totp(proto::NewTotp {
        otpauth_uri: "otpauth://totp/Bank:alice?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into(),
        login_id: Some(bank.clone()),
    }));
    let totp = |id: &[u8], origin: &str| {
        request::Body::BridgeTotp(proto::BridgeTotp {
            origin: origin.into(),
            top_origin: String::new(),
            item_id: id.to_vec(),
        })
    };
    let code = |reply: Reply| ErrorCode::try_from(reply.err().unwrap().code).unwrap();

    // The TOTP domain is open (the vault was just made), yet each code asks.
    assert!(fixture.unlocked(D::Totp));
    let before = agent.prompts.load(Ordering::SeqCst);
    for round in 1..=2 {
        let response::Body::TotpCode(reply) = fixture
            .call_as(Role::Bridge, totp(&bank, "https://example.com"))
            .unwrap()
        else {
            panic!("not a code");
        };
        assert_eq!(reply.code.len(), 6);
        assert_eq!(agent.prompts.load(Ordering::SeqCst), before + round);
    }
    // A cancelled prompt gives no code.
    agent.user_present.store(false, Ordering::SeqCst);
    assert_eq!(
        code(fixture.call_as(Role::Bridge, totp(&bank, "https://example.com"))),
        ErrorCode::UserCancelled
    );
    agent.user_present.store(true, Ordering::SeqCst);
    // Not for another site's page, and not without a code tied to the login.
    let prompts = agent.prompts.load(Ordering::SeqCst);
    assert_eq!(
        code(fixture.call_as(Role::Bridge, totp(&bank, "https://evil.test"))),
        ErrorCode::Denied
    );
    assert_eq!(
        agent.prompts.load(Ordering::SeqCst),
        prompts,
        "asked for nothing"
    );
    assert_eq!(
        code(fixture.call_as(Role::Bridge, totp(&other, "https://example.com"))),
        ErrorCode::ItemNotFound
    );
}

#[test]
fn the_bridge_saves_compares_and_updates_logins_of_the_page() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    fixture.admit_browser(&peer(Role::Bridge));
    let compare = |username: &str, password: &str| {
        let request = request::Body::BridgeCompare(proto::BridgeCompare {
            origin: "https://login.example.com".into(),
            top_origin: String::new(),
            username: username.into(),
            password: password.into(),
        });
        match fixture.call_as(Role::Bridge, request).unwrap() {
            response::Body::BridgeComparison(comparison) => comparison,
            _ => panic!("not a comparison"),
        }
    };
    // Nothing yet: a new login.
    assert!(compare("alice", "first password").item_id.is_empty());
    let saved = fixture
        .call_as(
            Role::Bridge,
            request::Body::BridgeSave(proto::BridgeSave {
                origin: "https://login.example.com".into(),
                top_origin: String::new(),
                title: String::new(),
                username: "alice".into(),
                password: "first password".into(),
            }),
        )
        .unwrap();
    let response::Body::ItemAdded(added) = saved else {
        panic!("not added");
    };
    // Saved with the page's origin and a title from its host.
    let response::Body::Item(item) = fixture.call(get(&added.item_id)).unwrap() else {
        panic!("not an item");
    };
    let Some(proto::item::Content::Login(login)) = item.content else {
        panic!("not a login");
    };
    assert_eq!(login.title, "login.example.com");
    assert_eq!(login.urls, ["https://login.example.com"]);

    let same = compare("alice", "first password");
    assert_eq!(
        (same.item_id.as_slice(), same.same),
        (added.item_id.as_slice(), true)
    );
    let changed = compare("alice", "second password");
    assert_eq!(
        (changed.item_id.as_slice(), changed.same),
        (added.item_id.as_slice(), false)
    );
    assert!(compare("bob", "first password").item_id.is_empty());

    let update = |origin: &str| {
        request::Body::BridgeUpdate(proto::BridgeUpdate {
            origin: origin.into(),
            top_origin: String::new(),
            item_id: added.item_id.clone(),
            password: "second password".into(),
        })
    };
    let refused = fixture.call_as(Role::Bridge, update("https://evil.test"));
    assert_eq!(refused.err().unwrap().code, ErrorCode::Denied as i32);
    fixture
        .call_as(Role::Bridge, update("https://login.example.com"))
        .unwrap();
    assert!(compare("alice", "second password").same);
    // The same account, typed with other capitals.
    let capitals = compare(" Alice ", "second password");
    assert_eq!(
        (capitals.item_id.as_slice(), capitals.same),
        (added.item_id.as_slice(), true)
    );
    // A page that asks for the password only (it remembers who signs in):
    // the login with that password is the one, and nothing is offered.
    let unnamed = compare("", "second password");
    assert!(unnamed.same && unnamed.item_id.is_empty());
    // Another password there: which login changed cannot be told, and no
    // login is to be overwritten by guessing.
    let unknown = compare("", "some other password");
    assert!(unknown.same && unknown.item_id.is_empty());
    // A page without logins still gets the offer to save.
    let elsewhere = request::Body::BridgeCompare(proto::BridgeCompare {
        origin: "https://other.test".into(),
        top_origin: String::new(),
        username: String::new(),
        password: "a password".into(),
    });
    let response::Body::BridgeComparison(fresh) = fixture.call_as(Role::Bridge, elsewhere).unwrap()
    else {
        panic!("not a comparison");
    };
    assert!(!fresh.same && fresh.item_id.is_empty());
    // A login saved without a user name is found again once the user name
    // shows.
    fixture
        .call_as(
            Role::Bridge,
            request::Body::BridgeSave(proto::BridgeSave {
                origin: "https://login.example.com".into(),
                top_origin: String::new(),
                title: String::new(),
                username: String::new(),
                password: "unnamed password".into(),
            }),
        )
        .unwrap();
    assert!(compare("carol", "unnamed password").same);
    assert!(!compare("carol", "carol password").same);
    // A frame of another site may do none of it.
    let framed = request::Body::BridgeSave(proto::BridgeSave {
        origin: "https://login.example.com".into(),
        top_origin: "https://evil.test".into(),
        title: String::new(),
        username: "mallory".into(),
        password: "x".into(),
    });
    assert_eq!(
        fixture.call_as(Role::Bridge, framed).err().unwrap().code,
        ErrorCode::Denied as i32
    );
}

#[test]
fn passkeys_are_made_and_used_through_the_bridge_with_the_user_each_time() {
    use std::sync::atomic::Ordering;

    use crate::port::testing::FakeAgent;

    let dir = tempfile::tempdir().unwrap();
    let agent = Arc::new(FakeAgent::new(9));
    let port: Arc<dyn crate::port::KeyAgentPort> = agent.clone();
    let fixture = Fixture {
        front: Front::local(
            dir.path().join("test.zpvault"),
            KeyStoreChoice::Platform,
            Some(port),
        ),
        _dir: dir,
    };
    fixture.create();
    let prompts = || agent.prompts.load(Ordering::SeqCst);
    let bridge = |request: request::Body| fixture.call_as(Role::Bridge, request);
    let code = |reply: Reply| ErrorCode::try_from(reply.err().unwrap().code).unwrap();
    let create = |user: &[u8], name: &str| proto::PasskeyCreate {
        origin: "https://login.example.com".into(),
        top_origin: String::new(),
        rp_id: "example.com".into(),
        rp_name: "Example".into(),
        user_handle: user.to_vec(),
        user_name: name.into(),
        user_display_name: name.into(),
        challenge: b"registration challenge".to_vec(),
        algorithms: vec![-7],
        exclude: Vec::new(),
        client_data_hash: Vec::new(),
    };
    let get = |chosen: &[u8]| proto::PasskeyGet {
        origin: "https://login.example.com".into(),
        top_origin: String::new(),
        rp_id: "example.com".into(),
        challenge: b"sign-in challenge".to_vec(),
        allow: Vec::new(),
        chosen: chosen.to_vec(),
        client_data_hash: Vec::new(),
        list_only: false,
    };
    let created = |reply: Reply| match reply.unwrap() {
        response::Body::PasskeyCreated(created) => created,
        other => panic!("not created: {other:?}"),
    };
    let asserted = |reply: Reply| match reply.unwrap() {
        response::Body::PasskeyAssertion(assertion) => assertion,
        other => panic!("not an assertion: {other:?}"),
    };

    // Made in the passkey worker, after the user was asked: the domain was
    // open (the vault was just made), yet the user is asked.
    assert!(fixture.unlocked(D::Passkey));
    let before = prompts();
    let alice = created(bridge(request::Body::PasskeyCreate(create(
        b"alice", "alice",
    ))));
    assert_eq!(prompts(), before + 1);
    assert_eq!(alice.algorithm, -7);
    let listed = fixture.list(D::Passkey, "");
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].title.as_str(), listed[0].username.as_str()),
        ("example.com", "alice")
    );

    // Signed with it, after the user was asked again.
    let assertion = asserted(bridge(request::Body::PasskeyGet(get(&[]))));
    assert_eq!(prompts(), before + 2);
    assert_eq!(assertion.credential_id, alice.credential_id);
    assert_eq!(assertion.user_handle, b"alice");
    assert!(zp_passkey::authenticator::verify(
        &alice.public_key,
        &assertion.authenticator_data,
        &assertion.client_data_json,
        &assertion.signature
    ));

    // Two accounts: the user is asked, chooses, and is not asked again for
    // that request; another request asks again.
    let bob = created(bridge(request::Body::PasskeyCreate(create(b"bob", "bob"))));
    let asked = prompts();
    let response::Body::PasskeyChoices(choices) =
        bridge(request::Body::PasskeyGet(get(&[]))).unwrap()
    else {
        panic!("a choice");
    };
    assert_eq!(prompts(), asked + 1);
    let names: Vec<&str> = choices
        .choices
        .iter()
        .map(|c| c.user_name.as_str())
        .collect();
    assert_eq!(names, ["alice", "bob"]);
    let picked = asserted(bridge(request::Body::PasskeyGet(get(&bob.credential_id))));
    assert_eq!(prompts(), asked + 1, "the pick is not asked again");
    assert_eq!(picked.user_handle, b"bob");
    let again = asserted(bridge(request::Body::PasskeyGet(get(&bob.credential_id))));
    assert_eq!(again.user_handle, b"bob");
    assert_eq!(prompts(), asked + 2, "the choice is used up");
    // A pick for another challenge is a new request: asked.
    bridge(request::Body::PasskeyGet(get(&[]))).unwrap();
    let other = proto::PasskeyGet {
        challenge: b"another challenge".to_vec(),
        ..get(&alice.credential_id)
    };
    let before_other = prompts();
    asserted(bridge(request::Body::PasskeyGet(other)));
    assert_eq!(prompts(), before_other + 1);

    // The user says no: nothing is made or signed.
    agent.user_present.store(false, Ordering::SeqCst);
    assert_eq!(
        code(bridge(request::Body::PasskeyCreate(create(
            b"carol", "carol"
        )))),
        ErrorCode::UserCancelled
    );
    assert_eq!(
        code(bridge(request::Body::PasskeyGet(get(&[])))),
        ErrorCode::UserCancelled
    );
    agent.user_present.store(true, Ordering::SeqCst);

    // What cannot succeed is refused before the user is asked.
    let quiet = prompts();
    let elsewhere = proto::PasskeyCreate {
        origin: "https://example.com.evil.net".into(),
        ..create(b"mallory", "mallory")
    };
    assert_eq!(
        code(bridge(request::Body::PasskeyCreate(elsewhere))),
        ErrorCode::Denied
    );
    let framed = proto::PasskeyGet {
        top_origin: "https://evil.net".into(),
        ..get(&[])
    };
    assert_eq!(
        code(bridge(request::Body::PasskeyGet(framed))),
        ErrorCode::Denied
    );
    let rsa = proto::PasskeyCreate {
        algorithms: vec![-257],
        ..create(b"dave", "dave")
    };
    assert_eq!(
        code(bridge(request::Body::PasskeyCreate(rsa))),
        ErrorCode::UnsupportedAlgorithm
    );
    assert_eq!(prompts(), quiet, "asked for nothing");

    // An excluded credential, a site without passkeys.
    let excluded = proto::PasskeyCreate {
        exclude: vec![alice.credential_id.clone()],
        ..create(b"alice-2", "alice")
    };
    assert_eq!(
        code(bridge(request::Body::PasskeyCreate(excluded))),
        ErrorCode::CredentialExcluded
    );
    let nothing = proto::PasskeyGet {
        origin: "https://example.net".into(),
        rp_id: String::new(),
        ..get(&[])
    };
    assert_eq!(
        code(bridge(request::Body::PasskeyGet(nothing))),
        ErrorCode::ItemNotFound
    );

    // Neither the agent broker nor the sync daemon may, and the front itself
    // cannot: it never holds the passkey domain.
    for role in [Role::Broker, Role::Sync] {
        assert_eq!(
            ErrorCode::try_from(
                fixture
                    .call_as(role, request::Body::PasskeyGet(get(&[])))
                    .err()
                    .unwrap()
                    .code
            )
            .unwrap(),
            ErrorCode::Denied
        );
    }
    let response::Body::Error(error) = fixture
        .front
        .engine
        .serve(request::Body::PasskeyGet(get(&[])))
    else {
        panic!("the front answered");
    };
    assert_eq!(error.code, ErrorCode::Internal as i32);
}

/// ADR-0011: without a usable Windows Hello, a vault is made only when the
/// user chose to go on without it.
#[test]
fn without_windows_hello_a_vault_is_made_only_if_the_user_says_so() {
    use std::sync::atomic::Ordering;

    use crate::port::testing::FakeAgent;

    let dir = tempfile::tempdir().unwrap();
    let agent = Arc::new(FakeAgent::new(3));
    agent.available.store(false, Ordering::SeqCst);
    let port: Arc<dyn crate::port::KeyAgentPort> = agent.clone();
    let fixture = Fixture {
        front: Front::local(
            dir.path().join("test.zpvault"),
            KeyStoreChoice::Platform,
            Some(port),
        ),
        _dir: dir,
    };
    let create = |without_hardware| {
        request::Body::CreateVault(proto::CreateVault {
            master_password: PASSWORD.into(),
            without_hardware,
            device_name: String::new(),
        })
    };
    assert_eq!(fixture.code(create(false)), ErrorCode::HardwareUnavailable);
    assert!(!fixture.status().vault_exists);

    fixture.call(create(true)).unwrap();
    let status = fixture.status();
    let available: Vec<bool> = status.domains.iter().map(|d| d.available).collect();
    assert_eq!(available, [true, false, false]);
    // No other device has them either: they are to be made here later.
    assert!(status.domains.iter().all(|d| !d.elsewhere));
}

/// ADR-0011 §2: a vault made without Windows Hello gets its one-time code
/// domain once Windows Hello is there; the worker serves it without asking
/// again.
#[test]
fn a_domain_is_set_up_later_and_served_by_its_worker() {
    use std::sync::atomic::Ordering;

    use crate::port::testing::FakeAgent;

    let dir = tempfile::tempdir().unwrap();
    let agent = Arc::new(FakeAgent::new(4));
    agent.available.store(false, Ordering::SeqCst);
    let port: Arc<dyn crate::port::KeyAgentPort> = agent.clone();
    let fixture = Fixture {
        front: Front::local(
            dir.path().join("test.zpvault"),
            KeyStoreChoice::Platform,
            Some(port),
        ),
        _dir: dir,
    };
    fixture
        .call(request::Body::CreateVault(proto::CreateVault {
            master_password: PASSWORD.into(),
            without_hardware: true,
            device_name: String::new(),
        }))
        .unwrap();
    let set_up = |domain: D| {
        request::Body::SetUpDomain(proto::SetUpDomain {
            domain: domain as i32,
        })
    };
    // Still no Windows Hello: nothing changes.
    assert_eq!(
        fixture.code(set_up(D::Totp)),
        ErrorCode::HardwareUnavailable
    );
    agent.available.store(true, Ordering::SeqCst);
    // The password domain holds the device signing key.
    fixture.lock();
    assert_eq!(fixture.code(set_up(D::Totp)), ErrorCode::Locked);
    fixture.unlock(D::Password, PASSWORD).unwrap();
    assert_eq!(fixture.code(set_up(D::Password)), ErrorCode::BadRequest);

    let prompts = agent.prompts.load(Ordering::SeqCst);
    let response::Body::Status(status) = fixture.call(set_up(D::Totp)).unwrap() else {
        panic!("not a status");
    };
    assert!(
        agent.prompts.load(Ordering::SeqCst) > prompts,
        "Hello was not asked"
    );
    let totp = status.domains[1];
    assert!(totp.available && totp.unlocked && !totp.elsewhere);
    assert!(!status.domains[2].available);
    assert_eq!(fixture.code(set_up(D::Totp)), ErrorCode::InvalidInput);

    // The worker holds the new domain: a code without asking again.
    let prompts = agent.prompts.load(Ordering::SeqCst);
    let id = fixture.add(new_item::Content::Totp(proto::NewTotp {
        otpauth_uri: TOTP_URI.into(),
        login_id: None,
    }));
    let response::Body::TotpCode(code) = fixture
        .call(request::Body::TotpCode(proto::TotpCode { item_id: id }))
        .unwrap()
    else {
        panic!("not a code");
    };
    assert_eq!(code.code.len(), 6);
    assert_eq!(agent.prompts.load(Ordering::SeqCst), prompts);
    assert_eq!(fixture.list(D::Totp, "").len(), 1);
}

fn agent_logins(origin: &str) -> request::Body {
    request::Body::AgentLogins(proto::AgentLogins {
        origin: origin.into(),
    })
}

fn agent_request(origin: &str) -> request::Body {
    request::Body::AgentRequestLogin(proto::AgentRequestLogin {
        origin: origin.into(),
        item_id: Vec::new(),
        agent: "test-agent 1.0".into(),
        page: origin.into(),
    })
}

fn agent_status(id: &[u8]) -> request::Body {
    request::Body::AgentRequestStatus(proto::AgentRequestStatus {
        request_id: id.to_vec(),
    })
}

impl Fixture {
    fn agent_state(&self, request: request::Body) -> proto::AgentRequestState {
        match self.call_as(Role::Broker, request).unwrap() {
            response::Body::AgentRequestState(state) => state,
            _ => panic!("not the state of a request"),
        }
    }
}

#[test]
fn the_agent_broker_gets_logins_without_secrets_and_asks_the_user() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    let id = fixture.add(login("Example", "hunter2-hunter2"));
    let list = match fixture
        .call_as(Role::Broker, agent_logins("https://example.com/login"))
        .unwrap()
    {
        response::Body::AgentLoginList(list) => list,
        _ => panic!("not a list of logins"),
    };
    assert_eq!(list.origin, "https://example.com");
    assert_eq!(list.logins.len(), 1);
    assert_eq!(list.logins[0].item_id, id);
    assert_eq!(list.logins[0].username, "alice");
    let state = fixture.agent_state(agent_request("https://example.com"));
    assert_eq!(state.state(), proto::AgentState::Pending);
    assert_eq!(state.item_id, id);
    for printed in [format!("{list:?}"), format!("{state:?}")] {
        assert!(!printed.contains("hunter2"), "{printed}");
    }
    let again = fixture.agent_state(agent_status(&state.request_id));
    assert_eq!(again.state(), proto::AgentState::Pending);

    // Nothing else of the vault.
    for request in [
        get(&id),
        request::Body::ListItems(proto::ListItems {
            domain: D::Password as i32,
            query: String::new(),
        }),
        request::Body::TotpCode(proto::TotpCode {
            item_id: id.clone(),
        }),
        request::Body::BridgeFind(proto::BridgeFind {
            origin: "https://example.com".into(),
            top_origin: String::new(),
        }),
        request::Body::BridgeFill(proto::BridgeFill {
            origin: "https://example.com".into(),
            top_origin: String::new(),
            item_id: id.clone(),
        }),
        request::Body::Unlock(proto::Unlock {
            domain: D::Password as i32,
            master_password: PASSWORD.into(),
        }),
        request::Body::Lock(proto::Lock { domain: None }),
        request::Body::AddItem(proto::AddItem {
            item: Some(proto::NewItem {
                content: Some(login("Mine", "hunter2-hunter2")),
            }),
        }),
        request::Body::ExportVault(proto::ExportVault::default()),
        request::Body::Shutdown(proto::Shutdown {}),
        // Nor fill a page itself, nor end what the user approved.
        request::Body::BridgeAgentFill(proto::BridgeAgentFill {
            origin: "https://example.com".into(),
            top_origin: String::new(),
            password: true,
            request_id: state.request_id.clone(),
        }),
        request::Body::BridgeAgentStart(proto::BridgeAgentStart {
            origin: "https://example.com".into(),
            top_origin: String::new(),
        }),
        request::Body::BridgeAgentNext(proto::BridgeAgentNext {
            request_id: state.request_id.clone(),
            link: String::new(),
        }),
        request::Body::BridgeAgentTotp(proto::BridgeAgentTotp {
            request_id: state.request_id.clone(),
            origin: "https://example.com".into(),
            top_origin: String::new(),
        }),
        request::Body::BridgeAgentEnd(proto::BridgeAgentEnd {
            request_id: state.request_id.clone(),
            signed_in: true,
            failure: String::new(),
        }),
        request::Body::AgentRevoke(proto::AgentRevoke {
            request_id: Vec::new(),
        }),
    ] {
        let error = fixture.call_as(Role::Broker, request).err().unwrap();
        assert_eq!(error.code, ErrorCode::Denied as i32);
    }
    // And what the broker may ask is the broker's (and the user's).
    for role in [Role::Bridge, Role::Sync, Role::KeyAgent] {
        for request in [
            agent_logins("https://example.com"),
            agent_request("https://example.com"),
            agent_status(&state.request_id),
            request::Body::AgentCancel(proto::AgentCancel {
                request_id: state.request_id.clone(),
            }),
        ] {
            let error = fixture.call_as(role, request).err().unwrap();
            assert_eq!(error.code, ErrorCode::Denied as i32, "{role:?}");
        }
    }
    assert!(fixture.unlocked(D::Password));
}

#[test]
fn records_of_the_audit_log_are_not_the_users_items() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    let id = fixture.add(login("Example", "hunter2-hunter2"));
    let record = fixture
        .agent_state(agent_request("https://example.com"))
        .request_id;
    // Not listed, not found.
    let items = fixture.list(D::Password, "");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].item_id, id);
    assert_eq!(fixture.list(D::Password, "example").len(), 1);
    assert_eq!(fixture.code(get(&record)), ErrorCode::ItemNotFound);
    // Neither changed nor deleted by a client.
    let update = request::Body::UpdateItem(proto::UpdateItem {
        item_id: record.clone(),
        item: Some(proto::NewItem {
            content: Some(login("Example", "hunter2-hunter2")),
        }),
    });
    assert_eq!(fixture.code(update), ErrorCode::ItemNotFound);
    let delete = request::Body::DeleteItem(proto::DeleteItem {
        item_id: record.clone(),
    });
    assert_eq!(fixture.code(delete), ErrorCode::ItemNotFound);
    let state = fixture.agent_state(agent_status(&record));
    assert_eq!(state.state(), proto::AgentState::Pending);
}

#[test]
fn locking_the_vault_revokes_the_requests_of_agents() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    fixture.add(login("Example", "hunter2-hunter2"));
    let record = fixture
        .agent_state(agent_request("https://example.com"))
        .request_id;
    fixture.lock();
    let state = fixture.agent_state(agent_status(&record));
    assert_eq!(state.state(), proto::AgentState::Revoked);
    // Locked, the broker learns that and nothing else.
    let error = fixture
        .call_as(Role::Broker, agent_logins("https://example.com"))
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::Locked as i32);
    fixture.unlock(D::Password, PASSWORD).unwrap();
    let state = fixture.agent_state(agent_status(&record));
    assert_eq!(state.state(), proto::AgentState::Revoked);
}

fn agent_decide(id: &[u8], approve: bool, master_password: &str) -> request::Body {
    request::Body::AgentDecide(proto::AgentDecide {
        request_id: id.to_vec(),
        approve,
        master_password: master_password.into(),
    })
}

fn agent_list(reply: Reply) -> Vec<proto::AgentRequestState> {
    match reply.unwrap() {
        response::Body::AgentRequestList(list) => list.requests,
        _ => panic!("not a list of requests"),
    }
}

impl Fixture {
    fn agent_pending(&self) -> Vec<proto::AgentRequestState> {
        agent_list(self.call(request::Body::AgentPending(proto::AgentPending {})))
    }

    fn agent_log(&self) -> Vec<proto::AgentRequestState> {
        agent_list(self.call(request::Body::AgentLog(proto::AgentLog { limit: 0 })))
    }

    fn decided(&self, request: request::Body) -> Result<proto::AgentRequestState, proto::Error> {
        match self.call(request)? {
            response::Body::AgentRequestState(state) => Ok(state),
            _ => panic!("not the state of a request"),
        }
    }
}

#[test]
fn approving_asks_for_windows_hello_every_time() {
    use std::sync::atomic::Ordering;

    use crate::port::testing::FakeAgent;

    let dir = tempfile::tempdir().unwrap();
    let agent = Arc::new(FakeAgent::new(5));
    let port: Arc<dyn crate::port::KeyAgentPort> = agent.clone();
    let fixture = Fixture {
        front: Front::local(
            dir.path().join("test.zpvault"),
            KeyStoreChoice::Platform,
            Some(port),
        ),
        _dir: dir,
    };
    fixture.create();
    fixture.add(login("Example", "hunter2-hunter2"));
    let example = "https://example.com";
    let prompts = || agent.prompts.load(Ordering::SeqCst);

    // The broker learns whether someone is there to approve.
    assert!(!fixture.status().agent_approver);
    let first = fixture.agent_state(agent_request(example));
    let shown = fixture.agent_pending();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].request_id, first.request_id);
    assert!(fixture.status().agent_approver);
    assert!(
        fixture
            .agent_state(agent_status(&first.request_id))
            .approver
    );

    // A dismissed prompt approves nothing.
    let before = prompts();
    agent.user_present.store(false, Ordering::SeqCst);
    assert_eq!(
        fixture.code(agent_decide(&first.request_id, true, "")),
        ErrorCode::UserCancelled
    );
    assert_eq!(prompts(), before + 1);
    let state = fixture.agent_state(agent_status(&first.request_id));
    assert_eq!(state.state(), proto::AgentState::Pending);
    // The check locked the TOTP domain first, and it stays locked.
    assert!(!fixture.unlocked(D::Totp));
    agent.user_present.store(true, Ordering::SeqCst);

    // Locked before, the TOTP domain is locked again after.
    let approved = fixture
        .decided(agent_decide(&first.request_id, true, ""))
        .unwrap();
    assert_eq!(approved.state(), proto::AgentState::Approved);
    assert_eq!(prompts(), before + 2);
    assert!(!fixture.unlocked(D::Totp));
    assert!(fixture.unlocked(D::Password));
    let state = fixture.agent_state(agent_status(&first.request_id));
    assert_eq!(state.state(), proto::AgentState::Approved);
    // What is approved is not approved again, and nobody is asked.
    fixture
        .decided(agent_decide(&first.request_id, true, ""))
        .unwrap();
    assert_eq!(prompts(), before + 2);

    // Open before, the TOTP domain stays open; the user is asked all the same.
    fixture.unlock(D::Totp, "").unwrap();
    assert_eq!(prompts(), before + 3);
    let second = fixture.agent_state(agent_request(example));
    let approved = fixture
        .decided(agent_decide(&second.request_id, true, ""))
        .unwrap();
    assert_eq!(approved.state(), proto::AgentState::Approved);
    assert_eq!(prompts(), before + 4);
    assert!(fixture.unlocked(D::Totp));

    // Denying asks nothing.
    let third = fixture.agent_state(agent_request(example));
    let denied = fixture
        .decided(agent_decide(&third.request_id, false, ""))
        .unwrap();
    assert_eq!(denied.state(), proto::AgentState::Denied);
    assert_eq!(prompts(), before + 4);

    // Neither the broker nor the extension's bridge nor the sync daemon may
    // decide, or see what waits.
    for role in [Role::Broker, Role::Bridge, Role::Sync] {
        for request in [
            agent_decide(&third.request_id, true, ""),
            request::Body::AgentPending(proto::AgentPending {}),
            request::Body::AgentLog(proto::AgentLog { limit: 0 }),
            request::Body::AgentRevoke(proto::AgentRevoke {
                request_id: third.request_id.clone(),
            }),
        ] {
            let error = fixture.call_as(role, request).err().unwrap();
            assert_eq!(error.code, ErrorCode::Denied as i32, "{role:?}");
        }
    }
}

#[test]
fn without_a_hardware_key_store_approving_takes_the_master_password() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    fixture.add(login("Example", "hunter2-hunter2"));
    let state = fixture.agent_state(agent_request("https://example.com"));
    for wrong in ["", "not the master password"] {
        assert_eq!(
            fixture.code(agent_decide(&state.request_id, true, wrong)),
            ErrorCode::WrongPassword
        );
    }
    let still = fixture.agent_state(agent_status(&state.request_id));
    assert_eq!(still.state(), proto::AgentState::Pending);
    let approved = fixture
        .decided(agent_decide(&state.request_id, true, PASSWORD))
        .unwrap();
    assert_eq!(approved.state(), proto::AgentState::Approved);
    // The audit log tells it.
    let log = fixture.agent_log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].state(), proto::AgentState::Approved);
    assert_eq!(log[0].decided_by, fixture.status().device_id);
}

/// The phone approves a request that the computer received: the decision
/// goes through sync, and the computer follows it (`docs/spec/broker.md`
/// §6.3).
#[test]
fn a_decision_made_on_another_device_comes_with_sync() {
    use zp_crypto::KdfParams;
    use zp_sync::{encode_ops, sync_in_memory};
    use zp_vault::{CreateOptions, JoinIdentity, KdfChoice, Store, Vault};

    let computer = fixture(KeyStoreChoice::None);
    let computer_path = computer._dir.path().join("test.zpvault");
    computer.create();
    computer.add(login("Example", "hunter2-hunter2"));
    // The phone joins the vault.
    let phone_dir = tempfile::tempdir().unwrap();
    let phone_path = phone_dir.path().join("phone.zpvault");
    {
        let mut vault = Vault::open(&computer_path).unwrap();
        vault.unlock_password(PASSWORD).unwrap();
        let identity = JoinIdentity::generate().unwrap();
        let grant = vault
            .grant(
                identity.device_id(),
                identity.sign_pk(),
                *identity.channel_key().public_bytes(),
                "phone",
            )
            .unwrap();
        let options = CreateOptions {
            kdf: KdfChoice::Fixed(KdfParams::MINIMUM),
            clock: None,
            device_name: Some("phone".into()),
        };
        Vault::join(&phone_path, identity, grant, PASSWORD, None, options).unwrap();
    }
    let phone = Fixture {
        front: Front::local(phone_path.clone(), KeyStoreChoice::None, None),
        _dir: phone_dir,
    };

    // The computer receives a request; sync brings its record to the phone.
    let request = computer.agent_state(agent_request("https://example.com"));
    sync_in_memory(
        &mut Store::open(&computer_path).unwrap(),
        &mut Store::open(&phone_path).unwrap(),
    )
    .unwrap();
    phone.unlock(D::Password, PASSWORD).unwrap();
    let log = phone.agent_log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].request_id, request.request_id);
    assert_eq!(log[0].state(), proto::AgentState::Pending);
    assert_eq!(log[0].device_id, computer.status().device_id);
    assert!(log[0].remaining_ms > 0);
    // Only the device that received a request shows it as waiting there.
    assert!(phone.agent_pending().is_empty());

    // The phone approves, with its master password: it has no key store.
    assert_eq!(
        phone.code(agent_decide(&request.request_id, true, "wrong")),
        ErrorCode::WrongPassword
    );
    let decided = phone
        .decided(agent_decide(&request.request_id, true, PASSWORD))
        .unwrap();
    let phone_device = phone.status().device_id;
    assert_eq!(decided.state(), proto::AgentState::Pending);
    assert_eq!(decided.decided_by, phone_device);

    // The computer follows as soon as the phone's ops come in.
    let still = computer.agent_state(agent_status(&request.request_id));
    assert_eq!(still.state(), proto::AgentState::Pending);
    let store = Store::open(&phone_path).unwrap();
    let ops = store.ops_after(store.device_id(), 0, 1000).unwrap();
    computer
        .call_as(
            Role::Sync,
            request::Body::SyncApply(proto::SyncApply {
                ops: encode_ops(&ops),
            }),
        )
        .unwrap();
    let state = computer.agent_state(agent_status(&request.request_id));
    assert_eq!(state.state(), proto::AgentState::Approved);
    assert_eq!(state.decided_by, phone_device);
}

#[test]
fn signing_in_for_an_agent_asks_the_user_again_for_the_code() {
    use std::sync::atomic::Ordering;

    use crate::port::testing::FakeAgent;

    let dir = tempfile::tempdir().unwrap();
    let agent = Arc::new(FakeAgent::new(5));
    let port: Arc<dyn crate::port::KeyAgentPort> = agent.clone();
    let fixture = Fixture {
        front: Front::local(
            dir.path().join("test.zpvault"),
            KeyStoreChoice::Platform,
            Some(port),
        ),
        _dir: dir,
    };
    fixture.create();
    let bank = fixture.add(login("Bank", "hunter2-hunter2"));
    fixture.add(new_item::Content::Totp(proto::NewTotp {
        otpauth_uri: "otpauth://totp/Bank:alice?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into(),
        login_id: Some(bank),
    }));
    fixture.admit_browser(&peer(Role::Bridge));
    let example = "https://example.com";
    let prompts = || agent.prompts.load(Ordering::SeqCst);
    let code = |reply: Reply| ErrorCode::try_from(reply.err().unwrap().code).unwrap();
    let start = || {
        let start = request::Body::BridgeAgentStart(proto::BridgeAgentStart {
            origin: example.into(),
            top_origin: String::new(),
        });
        match fixture.call_as(Role::Bridge, start).unwrap() {
            response::Body::BridgeAgentRun(run) => run.request_id,
            _ => panic!("ZeroPass did not start"),
        }
    };
    let fill = |id: &[u8]| {
        request::Body::BridgeAgentFill(proto::BridgeAgentFill {
            origin: example.into(),
            top_origin: String::new(),
            password: true,
            request_id: id.to_vec(),
        })
    };
    let totp = |id: &[u8]| {
        request::Body::BridgeAgentTotp(proto::BridgeAgentTotp {
            request_id: id.to_vec(),
            origin: example.into(),
            top_origin: String::new(),
        })
    };

    let request = fixture.agent_state(agent_request(example));
    fixture
        .decided(agent_decide(&request.request_id, true, ""))
        .unwrap();
    let id = start();
    assert_eq!(id, request.request_id);
    // Not before the password; nobody is asked.
    let before = prompts();
    assert_eq!(
        code(fixture.call_as(Role::Bridge, totp(&id))),
        ErrorCode::Denied
    );
    assert_eq!(prompts(), before);
    match fixture.call_as(Role::Bridge, fill(&id)).unwrap() {
        response::Body::BridgeCredential(credential) => {
            assert_eq!(credential.password, "hunter2-hunter2");
        }
        _ => panic!("no login"),
    }
    // The user is asked for the code, as for the extension's codes; once.
    let response::Body::TotpCode(reply) = fixture.call_as(Role::Bridge, totp(&id)).unwrap() else {
        panic!("not a code");
    };
    assert_eq!(reply.code.len(), 6);
    assert_eq!(prompts(), before + 1);
    assert_eq!(
        code(fixture.call_as(Role::Bridge, totp(&id))),
        ErrorCode::Denied
    );
    assert_eq!(prompts(), before + 1);

    // A dismissed prompt gives no code, and the code is not asked for again.
    let request = fixture.agent_state(agent_request(example));
    fixture
        .decided(agent_decide(&request.request_id, true, ""))
        .unwrap();
    let id = start();
    fixture.call_as(Role::Bridge, fill(&id)).unwrap();
    agent.user_present.store(false, Ordering::SeqCst);
    assert_eq!(
        code(fixture.call_as(Role::Bridge, totp(&id))),
        ErrorCode::UserCancelled
    );
    agent.user_present.store(true, Ordering::SeqCst);
    assert_eq!(
        code(fixture.call_as(Role::Bridge, totp(&id))),
        ErrorCode::Denied
    );
}

// ---------------------------------------------------------------------------
// The user's check (ADR-0018)
// ---------------------------------------------------------------------------

fn totp_code(id: &[u8]) -> request::Body {
    request::Body::TotpCode(proto::TotpCode {
        item_id: id.to_vec(),
    })
}

fn update(id: &[u8]) -> request::Body {
    request::Body::UpdateItem(proto::UpdateItem {
        item_id: id.to_vec(),
        item: Some(proto::NewItem {
            content: Some(login("Bank", "hunter2-hunter2")),
        }),
    })
}

fn delete(id: &[u8]) -> request::Body {
    request::Body::DeleteItem(proto::DeleteItem {
        item_id: id.to_vec(),
    })
}

fn export() -> request::Body {
    request::Body::ExportVault(proto::ExportVault {
        passphrase: "a passphrase for the export file".into(),
    })
}

fn kit() -> request::Body {
    request::Body::CreateRecoveryKit(proto::CreateRecoveryKit { replace: true })
}

fn offer() -> request::Body {
    request::Body::PairOffer(proto::PairOffer { hints: Vec::new() })
}

/// The attack of A6: `zp-cli` run by something else than the user, while the
/// vault is open in the application.
#[test]
fn an_open_vault_gives_no_secret_to_a_program_the_user_did_not_confirm() {
    use std::sync::atomic::Ordering;

    let agent = Arc::new(crate::port::testing::FakeAgent::new(5));
    let fixture = Fixture::with_agent(&agent);
    fixture.create();
    let bank = fixture.add(login("Bank", "hunter2-hunter2"));
    let code = fixture.add(new_item::Content::Totp(proto::NewTotp {
        otpauth_uri: TOTP_URI.into(),
        login_id: None,
    }));
    let prompts = || agent.prompts.load(Ordering::SeqCst);
    let cli = program(Role::Ui, 70, "/opt/zp-cli");

    // What holds no secret is free, and so is this: nobody is asked.
    let before = prompts();
    for free in [
        request::Body::Status(proto::Status {}),
        request::Body::ListItems(proto::ListItems {
            domain: D::Password as i32,
            query: String::new(),
        }),
        get(&code),
    ] {
        fixture.call_from(&cli, free).unwrap();
    }
    assert_eq!(prompts(), before);

    // Everything else asks the user, who says no.
    agent.user_present.store(false, Ordering::SeqCst);
    for asked in [
        get(&bank),
        totp_code(&code),
        update(&bank),
        delete(&bank),
        export(),
        kit(),
        offer(),
    ] {
        // Turning it down locks the domain it was asked through.
        agent.user_present.store(true, Ordering::SeqCst);
        fixture.unlock(D::Totp, "").unwrap();
        agent.user_present.store(false, Ordering::SeqCst);
        let before = prompts();
        let kind = format!("{asked:?}");
        assert_eq!(
            fixture.code_from(&cli, asked),
            ErrorCode::UserCancelled,
            "{kind}"
        );
        assert_eq!(prompts(), before + 1, "{kind}");
        fixture.front.with_checks(Checks::end_pauses);
    }
    let told = fixture.front.notices();
    assert_eq!(told[0], "The program zp-cli wants to read “Bank”.");
    assert_eq!(told[3], "The program zp-cli wants to delete “Bank”.");
    assert_eq!(
        told[4],
        "The program zp-cli wants to export your whole vault."
    );
    assert_eq!(fixture.list(D::Password, "").len(), 1);
    // The application goes on without being asked.
    let before = prompts();
    fixture.call(get(&bank)).unwrap();
    assert_eq!(prompts(), before);

    // Yes: this program, for what it reads, until the vault is locked.
    agent.user_present.store(true, Ordering::SeqCst);
    fixture.call_from(&cli, get(&bank)).unwrap();
    fixture.unlock(D::Totp, "").unwrap();
    let before = prompts();
    fixture.call_from(&cli, get(&bank)).unwrap();
    fixture.call_from(&cli, totp_code(&code)).unwrap();
    fixture.call_from(&cli, update(&bank)).unwrap();
    assert_eq!(prompts(), before);
    // Not another run of the same program, whatever number it gets.
    let mut again = program(Role::Ui, 70, "/opt/zp-cli");
    again.process.started = Some(1);
    agent.user_present.store(false, Ordering::SeqCst);
    for other in [program(Role::Ui, 71, "/opt/zp-cli"), again] {
        assert_eq!(
            fixture.code_from(&other, get(&bank)),
            ErrorCode::UserCancelled
        );
        fixture.front.with_checks(Checks::end_pauses);
    }

    // Locked and opened again by the application: confirmed anew.
    fixture.lock();
    fixture.unlock(D::Password, PASSWORD).unwrap();
    assert_eq!(
        fixture.code_from(&cli, get(&bank)),
        ErrorCode::UserCancelled
    );
    fixture.front.with_checks(Checks::end_pauses);
    // Asking to unlock what is open already is no way around it.
    let unlock = |domain: D, password: &str| {
        request::Body::Unlock(proto::Unlock {
            domain: domain as i32,
            master_password: password.into(),
        })
    };
    assert_eq!(
        fixture.code_from(&cli, unlock(D::Password, "a guess at the password")),
        ErrorCode::WrongPassword
    );
    assert_eq!(
        fixture.code_from(&cli, unlock(D::Totp, "")),
        ErrorCode::UserCancelled
    );
    fixture.front.with_checks(Checks::end_pauses);
    assert_eq!(
        fixture.code_from(&cli, get(&bank)),
        ErrorCode::UserCancelled
    );
    // Whoever knows the master password needs no other check.
    fixture
        .call_from(
            &cli,
            request::Body::Unlock(proto::Unlock {
                domain: D::Password as i32,
                master_password: PASSWORD.into(),
            }),
        )
        .unwrap();
    fixture.call_from(&cli, get(&bank)).unwrap();
}

#[test]
fn what_takes_the_whole_vault_is_confirmed_every_time() {
    use std::sync::atomic::Ordering;

    let agent = Arc::new(crate::port::testing::FakeAgent::new(5));
    let fixture = Fixture::with_agent(&agent);
    fixture.create();
    fixture.add(login("Bank", "hunter2-hunter2"));
    let prompts = || agent.prompts.load(Ordering::SeqCst);
    // Every domain is open and the program is confirmed: once all the same.
    for request in [export(), export(), kit(), kit(), offer()] {
        let before = prompts();
        fixture.call(request).unwrap();
        assert_eq!(prompts(), before + 1);
        assert!(fixture.unlocked(D::Totp) && fixture.unlocked(D::Passkey));
    }
    // A dismissed prompt: nothing comes out.
    agent.user_present.store(false, Ordering::SeqCst);
    for request in [export(), kit(), offer()] {
        assert_eq!(fixture.code(request), ErrorCode::UserCancelled);
    }
    // Locked, nobody is asked before the master password.
    fixture.lock();
    let before = prompts();
    assert_eq!(fixture.code(export()), ErrorCode::Locked);
    assert_eq!(prompts(), before);
}

#[test]
fn asking_again_until_the_user_gives_in_does_not_work() {
    use std::sync::atomic::Ordering;

    let agent = Arc::new(crate::port::testing::FakeAgent::new(5));
    let fixture = Fixture::with_agent(&agent);
    fixture.create();
    let bank = fixture.add(login("Bank", "hunter2-hunter2"));
    let prompts = || agent.prompts.load(Ordering::SeqCst);
    agent.user_present.store(false, Ordering::SeqCst);
    let cli = |pid| program(Role::Ui, pid, "/opt/zp-cli");
    assert_eq!(
        fixture.code_from(&cli(70), get(&bank)),
        ErrorCode::UserCancelled
    );
    // Not even if the user would give in now, nor for a new process, nor
    // another way to the same prompt.
    agent.user_present.store(true, Ordering::SeqCst);
    let before = prompts();
    let unlock = request::Body::Unlock(proto::Unlock {
        domain: D::Totp as i32,
        master_password: String::new(),
    });
    for (pid, request) in [
        (70, get(&bank)),
        (71, get(&bank)),
        (72, export()),
        (73, unlock),
    ] {
        assert_eq!(
            fixture.code_from(&cli(pid), request),
            ErrorCode::CheckPaused
        );
    }
    assert_eq!(prompts(), before);
    // The application the user works with is not held up by it, and the
    // extension is asked for on its own.
    fixture.call(export()).unwrap();
    fixture.admit_browser(&program(Role::Bridge, 80, "/opt/zp-nmh"));
    fixture.front.with_checks(Checks::end_pauses);
    fixture.call_from(&cli(70), get(&bank)).unwrap();
}

#[test]
fn without_a_key_store_the_master_password_confirms() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    let bank = fixture.add(login("Bank", "hunter2-hunter2"));
    let cli = program(Role::Ui, 70, "/opt/zp-cli");
    for request in [get(&bank), delete(&bank), export(), kit(), offer()] {
        assert_eq!(fixture.code_from(&cli, request), ErrorCode::PasswordNeeded);
    }
    assert_eq!(
        fixture.code_from(&cli, check("not the master password")),
        ErrorCode::WrongPassword
    );
    assert_eq!(
        fixture.code_from(&cli, get(&bank)),
        ErrorCode::PasswordNeeded
    );
    fixture.call_from(&cli, check(PASSWORD)).unwrap();
    fixture.call_from(&cli, get(&bank)).unwrap();
    fixture.call_from(&cli, get(&bank)).unwrap();
    // One thing that is confirmed every time, by this program.
    let other = program(Role::Ui, 71, "/opt/zp-cli");
    assert_eq!(
        fixture.code_from(&other, export()),
        ErrorCode::PasswordNeeded
    );
    fixture.call_from(&cli, export()).unwrap();
    assert_eq!(fixture.code_from(&cli, export()), ErrorCode::PasswordNeeded);
    // The application that made the vault is confirmed, but not for this.
    fixture.call(get(&bank)).unwrap();
    assert_eq!(fixture.code(export()), ErrorCode::PasswordNeeded);

    // With a key store, the password does not stand in for it.
    let agent = Arc::new(crate::port::testing::FakeAgent::new(5));
    let fixture = Fixture::with_agent(&agent);
    fixture.create();
    assert_eq!(
        fixture.code_from(&cli, check(PASSWORD)),
        ErrorCode::BadRequest
    );
}

#[test]
fn a_client_is_told_to_start_the_key_agent() {
    let agent = Arc::new(crate::port::testing::FakeAgent::new(5));
    let made = Fixture::with_agent(&agent);
    made.create();
    let bank = made.add(login("Bank", "hunter2-hunter2"));
    // The same vault, in a daemon no key agent is attached to.
    let path = made._dir.path().join("test.zpvault");
    made.lock();
    let fixture = Fixture {
        front: Front::local(path, KeyStoreChoice::Platform, None),
        _dir: tempfile::tempdir().unwrap(),
    };
    fixture.unlock(D::Password, PASSWORD).unwrap();
    fixture.call(get(&bank)).unwrap();
    let cli = program(Role::Ui, 70, "/opt/zp-cli");
    for request in [get(&bank), export(), kit(), offer()] {
        assert_eq!(fixture.code_from(&cli, request), ErrorCode::CheckNeeded);
    }
    assert!(fixture.front.notices().is_empty());
}

/// The attack of A6 through the extension's program: `zp-nmh` started by
/// something else than the browser, with an origin of its choice.
#[test]
fn a_bridge_without_the_token_of_its_browser_gets_no_secret() {
    use std::sync::atomic::Ordering;

    let agent = Arc::new(crate::port::testing::FakeAgent::new(5));
    let fixture = Fixture::with_agent(&agent);
    fixture.create();
    let bank = fixture.add(login("Bank", "hunter2-hunter2"));
    let prompts = || agent.prompts.load(Ordering::SeqCst);
    let origin = "https://example.com";
    let fill = || {
        request::Body::BridgeFill(proto::BridgeFill {
            origin: origin.into(),
            top_origin: String::new(),
            item_id: bank.clone(),
        })
    };
    let find = || {
        request::Body::BridgeFind(proto::BridgeFind {
            origin: origin.into(),
            top_origin: String::new(),
        })
    };
    let secret = [
        fill(),
        request::Body::BridgeCompare(proto::BridgeCompare {
            origin: origin.into(),
            top_origin: String::new(),
            username: "alice".into(),
            password: "a guess".into(),
        }),
        request::Body::BridgeUpdate(proto::BridgeUpdate {
            origin: origin.into(),
            item_id: bank.clone(),
            password: "the attacker's".into(),
            top_origin: String::new(),
        }),
        request::Body::BridgeAgentStart(proto::BridgeAgentStart {
            origin: origin.into(),
            top_origin: String::new(),
        }),
    ];
    let forged = program(Role::Bridge, 80, "/opt/zp-nmh");
    let before = prompts();
    fixture.call_from(&forged, find()).unwrap();
    for request in &secret {
        assert_eq!(
            fixture.code_from(&forged, request.clone()),
            ErrorCode::CheckNeeded
        );
    }
    // A made-up token, without and with asking the user, who says no.
    assert_eq!(
        fixture.code_from(&forged, bridge_check(&[7; 32], false, &[])),
        ErrorCode::CheckNeeded
    );
    assert_eq!(prompts(), before);
    agent.user_present.store(false, Ordering::SeqCst);
    assert_eq!(
        fixture.code_from(&forged, bridge_check(&[7; 32], true, &[])),
        ErrorCode::UserCancelled
    );
    assert_eq!(
        fixture.code_from(&forged, bridge_check(&[], true, &[])),
        ErrorCode::CheckPaused
    );
    agent.user_present.store(true, Ordering::SeqCst);
    fixture.front.with_checks(Checks::end_pauses);

    // The browser, confirmed: its next process shows the token.
    let browser = program(Role::Bridge, 81, "/opt/zp-nmh");
    let token = fixture.admit_browser(&browser);
    assert_eq!(token.len(), 32);
    assert!(fixture.front.notices().contains(
        &"The browser extension wants to use the logins of your vault until you close the browser."
            .to_owned()
    ));
    fixture.call_from(&browser, fill()).unwrap();
    assert_eq!(fixture.code_from(&forged, fill()), ErrorCode::CheckNeeded);
    let next = program(Role::Bridge, 82, "/opt/zp-nmh");
    let before = prompts();
    fixture
        .call_from(&next, bridge_check(&token, false, &[]))
        .unwrap();
    fixture.call_from(&next, fill()).unwrap();
    // Locking keeps the token, which gives nothing meanwhile.
    fixture.lock();
    assert_eq!(fixture.code_from(&next, fill()), ErrorCode::Locked);
    fixture.unlock(D::Password, PASSWORD).unwrap();
    fixture.call_from(&next, fill()).unwrap();
    assert_eq!(prompts(), before);
    // It runs out.
    fixture.front.with_checks(Checks::expire_tokens);
    assert_eq!(fixture.code_from(&next, fill()), ErrorCode::CheckNeeded);
    assert_eq!(
        fixture.code_from(&next, bridge_check(&token, false, &[])),
        ErrorCode::CheckNeeded
    );
    // A program of the user interface is no way around it.
    assert_eq!(
        fixture.code_from(
            &program(Role::Ui, 70, "/opt/zp-cli"),
            bridge_check(&[], true, &[])
        ),
        ErrorCode::Denied
    );
    agent.user_present.store(false, Ordering::SeqCst);
    assert_eq!(
        fixture.code_from(&program(Role::Ui, 70, "/opt/zp-cli"), fill()),
        ErrorCode::UserCancelled
    );
}

#[test]
fn without_a_key_store_the_application_admits_the_browser() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    let browser = program(Role::Bridge, 80, "/opt/zp-nmh");
    let other = program(Role::Bridge, 81, "/opt/zp-nmh");
    let ask = |peer: &Peer, ticket: &[u8]| match fixture
        .call_from(peer, bridge_check(&[], true, ticket))
        .unwrap()
    {
        response::Body::BridgeChecked(checked) => checked,
        _ => panic!("not an answer to the check"),
    };
    assert_eq!(
        fixture.code(bridge_admit(true, PASSWORD)),
        ErrorCode::InvalidInput
    );
    let first = ask(&browser, &[]);
    assert!(first.token.is_empty() && first.ticket.len() == 16);
    assert!(fixture.status().bridge_waits);
    // One at a time; and still waiting.
    assert_eq!(
        fixture.code_from(&other, bridge_check(&[], true, &[])),
        ErrorCode::CheckPaused
    );
    assert_eq!(ask(&browser, &first.ticket).ticket, first.ticket);
    assert_eq!(
        fixture.code(bridge_admit(true, "not the master password")),
        ErrorCode::WrongPassword
    );
    assert!(fixture.status().bridge_waits);
    fixture.call(bridge_admit(true, PASSWORD)).unwrap();
    assert!(!fixture.status().bridge_waits);
    // Only who asked gets the token, once.
    assert!(ask(&other, &[]).token.is_empty());
}

#[test]
fn the_browser_is_turned_down_in_the_application() {
    let fixture = fixture(KeyStoreChoice::None);
    fixture.create();
    let browser = program(Role::Bridge, 80, "/opt/zp-nmh");
    fixture
        .call_from(&browser, bridge_check(&[], true, &[]))
        .unwrap();
    fixture.call(bridge_admit(false, "")).unwrap();
    assert!(!fixture.status().bridge_waits);
    assert_eq!(
        fixture.code_from(&browser, bridge_check(&[], true, &[])),
        ErrorCode::CheckPaused
    );
}
