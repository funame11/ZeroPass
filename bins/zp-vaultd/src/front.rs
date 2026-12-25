//! The process the clients talk to (ADR-0007, `docs/spec/ipc.md` §5).
//!
//! It holds the password domain and nothing else. What concerns the TOTP or
//! the passkey domain it passes to that domain's worker; what needs the keys
//! of every domain at once it passes to a short-lived process, to which each
//! holder hands its key sealed. The vault keys of the hardware-bound domains
//! are therefore never in this process's memory.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use zeroize::Zeroizing;
use zp_crypto::DomainId;
use zp_ipc::proto::{self, ErrorCode, Role, new_item, request, response};
use zp_ipc::{Handler, Peer, PeerProcess, RelayEnd};

use crate::agent::AgentLink;
use crate::back::{Back, ProcessSpawner, Spawner};
use crate::backup::KEEP_BACKUP;
use crate::checks::{self, Checks, Ticket, quoted};
use crate::convert::{self, bad_request, vault_error};
use crate::port::KeyAgentPort;
use crate::service::{KeyStoreChoice, Reply, Scope, Service, Storage, log};

/// The hardware-bound domains: each has a worker.
const WORKED: [DomainId; 2] = [DomainId::Totp, DomainId::Passkey];

/// How much longer than a pairing offer its process is kept: the offer's own
/// clock decides, this only clears up.
const OFFER_GRACE: Duration = Duration::from_secs(5);

/// How long the user has to pick one of several passkeys without being asked
/// again (`docs/spec/passkey.md` §9).
const CHOICE_TIME: Duration = Duration::from_secs(120);

/// A request for an assertion that found several passkeys, for which the
/// user was just verified: the same request, with one of them picked, is
/// signed without asking again. Nothing in it is secret.
struct PendingChoice {
    request: proto::PasskeyGet,
    choices: Vec<Vec<u8>>,
    expires: Instant,
}

impl PendingChoice {
    /// Whether `request` is the pending one with one of its passkeys picked.
    fn answered_by(&self, request: &proto::PasskeyGet) -> bool {
        let pending = &self.request;
        Instant::now() < self.expires
            && request.origin == pending.origin
            && request.top_origin == pending.top_origin
            && request.rp_id == pending.rp_id
            && request.challenge == pending.challenge
            && request.client_data_hash == pending.client_data_hash
            && request.allow == pending.allow
            && self.choices.contains(&request.chosen)
    }
}

/// The processes behind the front.
struct Backs {
    totp: Box<dyn Back>,
    passkey: Box<dyn Back>,
    /// The process that holds a pairing offer and the keys to hand over,
    /// until the offer is used or has expired.
    offer: Option<(Box<dyn Back>, Instant)>,
    /// Passkeys the user is picking from, if any.
    choice: Option<PendingChoice>,
    /// The process that holds a backup file a client handed in, and when a
    /// client last had to do with it. The file is only opened in there.
    restore: Option<(Box<dyn Back>, Instant)>,
    /// Which programs the user confirmed.
    checks: Checks,
}

impl Backs {
    fn worker(&mut self, domain: DomainId) -> Option<&mut dyn Back> {
        match domain {
            DomainId::Password => None,
            DomainId::Totp => Some(self.totp.as_mut()),
            DomainId::Passkey => Some(self.passkey.as_mut()),
        }
    }
}

/// The vault daemon as its clients see it.
pub(crate) struct Front {
    /// This process's own hold on the vault: the password domain.
    engine: Service,
    agent: Arc<AgentLink>,
    spawner: Box<dyn Spawner>,
    /// Whether the hardware key store is reached through a key agent that a
    /// client has to start.
    needs_agent: bool,
    /// Locked for a whole request: one at a time, across all processes.
    backs: Mutex<Backs>,
}

fn done() -> Reply {
    Ok(response::Body::Done(proto::Done {}))
}

fn as_result(reply: response::Body) -> Reply {
    match reply {
        response::Body::Error(error) => Err(error),
        reply => Ok(reply),
    }
}

/// The domain a new item is stored in.
fn domain_of_new(item: Option<&proto::NewItem>) -> DomainId {
    match item.and_then(|item| item.content.as_ref()) {
        Some(new_item::Content::Totp(_)) => DomainId::Totp,
        _ => DomainId::Password,
    }
}

impl Front {
    fn build(
        path: PathBuf,
        key_store: KeyStoreChoice,
        agent: Arc<AgentLink>,
        port: Arc<dyn KeyAgentPort>,
        spawner: Box<dyn Spawner>,
        needs_agent: bool,
    ) -> Result<Self, proto::Error> {
        Ok(Self {
            engine: Service::new(Storage::File(path), key_store, Scope::Front, port)?,
            backs: Mutex::new(Backs {
                totp: spawner.back(Scope::Domain(DomainId::Totp)),
                passkey: spawner.back(Scope::Domain(DomainId::Passkey)),
                offer: None,
                choice: None,
                restore: None,
                checks: Checks::default(),
            }),
            needs_agent,
            agent,
            spawner,
        })
    }

    /// The daemon: the other processes are children of this one, started
    /// from `executable`.
    pub(crate) fn new(
        path: PathBuf,
        key_store: KeyStoreChoice,
        executable: PathBuf,
    ) -> Result<Self, proto::Error> {
        let agent = Arc::new(AgentLink::default());
        let port: Arc<dyn KeyAgentPort> = agent.clone();
        let spawner = ProcessSpawner::new(executable, path.clone(), key_store, Arc::clone(&port));
        let needs_agent = key_store == KeyStoreChoice::Platform;
        Self::build(path, key_store, agent, port, Box::new(spawner), needs_agent)
    }

    /// For tests: the other processes run on threads of this one, over the
    /// same pipes, each on a vault handle of its own. Without `port`, the
    /// hardware key store is whatever key agent attaches.
    #[cfg(test)]
    pub(crate) fn local(
        path: PathBuf,
        key_store: KeyStoreChoice,
        port: Option<Arc<dyn KeyAgentPort>>,
    ) -> Self {
        let agent = Arc::new(AgentLink::default());
        let needs_agent = port.is_none() && key_store == KeyStoreChoice::Platform;
        let port = port.unwrap_or_else(|| agent.clone());
        let spawner = ProcessSpawner::threads(path.clone(), key_store, Arc::clone(&port));
        match Self::build(path, key_store, agent, port, Box::new(spawner), needs_agent) {
            Ok(front) => front,
            Err(error) => panic!("{}", error.message),
        }
    }

    /// Whether a pairing offer waits for the other device.
    #[cfg(test)]
    pub(crate) fn offer_waits(&self) -> bool {
        self.backs().offer.is_some()
    }

    /// What the user was told before being asked to confirm, so far.
    #[cfg(test)]
    pub(crate) fn notices(&self) -> Vec<String> {
        self.agent
            .notices
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    /// The checks themselves, to let time pass.
    #[cfg(test)]
    pub(crate) fn with_checks(&self, change: impl FnOnce(&mut Checks)) {
        change(&mut self.backs().checks);
    }

    /// Lets the waiting pairing offer run out now.
    #[cfg(test)]
    pub(crate) fn expire_offer(&self) {
        if let Some((_, expires)) = self.backs().offer.as_mut() {
            *expires = Instant::now();
        }
    }

    fn backs(&self) -> MutexGuard<'_, Backs> {
        // A panic in a request must not take the daemon's other clients with it.
        self.backs
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Called periodically: locks what has been idle for too long in this
    /// process (the workers watch their own clocks) and ends the process of
    /// a pairing offer nobody used.
    pub(crate) fn tick(&self) {
        self.engine.tick();
        // A request in progress holds the lock; the next tick will do.
        if let Ok(mut backs) = self.backs.try_lock() {
            backs
                .checks
                .follow(self.engine.unlocked(DomainId::Password));
            backs.checks.tick();
            let now = Instant::now();
            if backs
                .offer
                .as_ref()
                .is_some_and(|(_, expires)| now >= *expires)
            {
                backs.offer = None;
            }
            if backs
                .choice
                .as_ref()
                .is_some_and(|choice| now >= choice.expires)
            {
                backs.choice = None;
            }
            if backs
                .restore
                .as_ref()
                .is_some_and(|(_, used)| now.duration_since(*used) >= KEEP_BACKUP)
            {
                backs.restore = None;
            }
        }
    }

    /// Wipes every key, in every process.
    #[cfg(test)]
    pub(crate) fn lock_all(&self) {
        let mut backs = self.backs();
        self.lock(&mut backs, None);
    }

    /// Ends the other processes, with whatever they hold. For when the daemon
    /// stops.
    pub(crate) fn stop(&self) {
        let mut backs = self.backs();
        self.lock(&mut backs, None);
        backs.restore = None;
        backs.totp.stop();
        backs.passkey.stop();
    }

    fn lock(&self, backs: &mut Backs, domain: Option<DomainId>) {
        let everything = request::Body::Lock(proto::Lock { domain: None });
        // Whatever is locked, a waiting pairing offer is withdrawn: its
        // process holds the keys of every domain. So is a pending choice of
        // passkeys: the user is asked again.
        backs.offer = None;
        backs.choice = None;
        if domain.is_none_or(|domain| domain == DomainId::Password) {
            self.engine.lock_all();
            backs.checks.locked();
        }
        for worked in WORKED {
            if domain.is_none_or(|domain| domain == worked)
                && let Some(worker) = backs.worker(worked)
                && worker.unlocked(worked)
            {
                worker.call(everything.clone());
            }
        }
    }

    /// What the vault looks like across all processes.
    fn status(&self, backs: &mut Backs) -> Reply {
        let mut status = match self.engine.serve(request::Body::Status(proto::Status {})) {
            response::Body::Status(status) => status,
            other => return as_result(other),
        };
        for worked in WORKED {
            let wanted = convert::domain_to_proto(worked) as i32;
            let Some(entry) = status
                .domains
                .iter_mut()
                .find(|entry| entry.domain == wanted && entry.available)
            else {
                continue;
            };
            if let Some(worker) = backs.worker(worked) {
                entry.unlocked = worker.unlocked(worked);
            }
        }
        status.bridge_waits = backs.checks.waits();
        Ok(response::Body::Status(status))
    }

    /// Has the holder of `domain` answer `request`.
    fn route(&self, backs: &mut Backs, domain: DomainId, request: request::Body) -> Reply {
        match backs.worker(domain) {
            None => as_result(self.engine.serve(request)),
            Some(worker) => as_result(worker.call(request)),
        }
    }

    /// Has the holder of `domain` seal its slot key to `to`.
    fn export(
        &self,
        backs: &mut Backs,
        domain: DomainId,
        to: &[u8; zp_crypto::PUBLIC_KEY_LEN],
    ) -> Result<(u32, Vec<u8>), proto::Error> {
        match backs.worker(domain) {
            None => self.engine.export(domain, to),
            Some(worker) => {
                // A worker that is not running holds nothing; do not start
                // it to hear that.
                if !worker.unlocked(domain) {
                    return Err(convert::locked(domain));
                }
                worker.export(domain, to)
            }
        }
    }

    /// A process that holds every domain of the vault: each holder hands it
    /// its key, sealed. Fails with `Locked` for the first domain that is not
    /// unlocked.
    fn whole_with_keys(&self, backs: &mut Backs) -> Result<Box<dyn Back>, proto::Error> {
        let mut domains = Vec::new();
        for domain in DomainId::ALL {
            if self.engine.has_domain(domain)? {
                domains.push(domain);
            }
        }
        self.whole_with(backs, &domains)
    }

    /// A process for the whole vault that holds `domains`, each handed over
    /// by its holder. Fails with `Locked` for the first one that is not
    /// unlocked.
    fn whole_with(
        &self,
        backs: &mut Backs,
        domains: &[DomainId],
    ) -> Result<Box<dyn Back>, proto::Error> {
        // Find out what is locked before a process is started for nothing.
        for &domain in domains {
            let unlocked = match backs.worker(domain) {
                None => self.engine.unlocked(domain),
                Some(worker) => worker.unlocked(domain),
            };
            if !unlocked {
                return Err(convert::locked(domain));
            }
        }
        let mut whole = self.spawner.back(Scope::Whole);
        let to = whole.import_key()?;
        for &domain in domains {
            let (epoch, sealed) = self.export(backs, domain, &to)?;
            whole.import(domain, epoch, sealed)?;
        }
        Ok(whole)
    }

    /// Hands domain `worked`, unlocked in `whole`, to its worker so that the
    /// user is not asked again. A failure leaves the domain merely locked.
    fn hand_to_worker(&self, backs: &mut Backs, whole: &mut dyn Back, worked: DomainId) {
        let Some(worker) = backs.worker(worked) else {
            return;
        };
        let handed = worker.import_key().and_then(|to| {
            let (epoch, sealed) = whole.export(worked, &to)?;
            worker.import(worked, epoch, sealed)
        });
        if let Err(error) = handed {
            log(&format!(
                "the {} domain starts locked: {}",
                convert::domain_name(worked),
                error.message
            ));
        }
    }

    /// After `whole` has made the vault file what it is now (created,
    /// recovered or joined): unlocks the password domain here, and hands the
    /// other domains to their workers so that the user is not asked again.
    fn adopt(
        &self,
        backs: &mut Backs,
        whole: &mut dyn Back,
        master_password: &str,
    ) -> Result<(), proto::Error> {
        self.engine.reset();
        for worked in WORKED {
            if let Some(worker) = backs.worker(worked) {
                worker.reset()?;
            }
        }
        as_result(self.engine.serve(request::Body::Unlock(proto::Unlock {
            domain: proto::Domain::Password as i32,
            master_password: master_password.to_owned(),
        })))?;
        for worked in WORKED {
            if self.engine.has_domain(worked)? {
                self.hand_to_worker(backs, whole, worked);
            }
        }
        Ok(())
    }

    /// Makes the TOTP or passkey domain on this device (ADR-0011 §2): in a
    /// process for the whole vault that holds the password domain (for the
    /// device signing key), which then hands the new domain to its worker.
    fn set_up_domain(&self, backs: &mut Backs, request: proto::SetUpDomain) -> Reply {
        let domain = convert::domain_from_proto(request.domain)?;
        if !WORKED.contains(&domain) {
            return Err(bad_request(
                "only the TOTP and passkey domains are set up later",
            ));
        }
        let mut whole = self.whole_with(backs, &[DomainId::Password])?;
        as_result(whole.call(request::Body::SetUpDomain(request)))?;
        self.hand_to_worker(backs, whole.as_mut(), domain);
        self.status(backs)
    }

    fn create_vault(&self, backs: &mut Backs, request: proto::CreateVault) -> Reply {
        if self.engine.exists() {
            return Err(vault_error(zp_vault::VaultError::AlreadyExists));
        }
        let mut whole = self.spawner.back(Scope::Whole);
        let password = Zeroizing::new(request.master_password.clone());
        as_result(whole.call(request::Body::CreateVault(request)))?;
        self.adopt(backs, whole.as_mut(), &password)?;
        self.status(backs)
    }

    fn recover_vault(&self, backs: &mut Backs, request: proto::RecoverVault) -> Reply {
        // Recovery rewrites the key slots and gives this copy a new identity:
        // nothing that is open or unlocked survives it.
        self.lock(backs, None);
        let mut whole = self.spawner.back(Scope::Whole);
        let password = Zeroizing::new(request.new_master_password.clone());
        as_result(whole.call(request::Body::RecoverVault(request)))?;
        self.adopt(backs, whole.as_mut(), &password)?;
        self.status(backs)
    }

    /// Passes what concerns a backup file from outside to the process that
    /// holds it, which the first part starts.
    fn with_backup(&self, backs: &mut Backs, request: request::Body) -> Reply {
        if matches!(&request, request::Body::PutBackup(put) if put.offset == 0) {
            backs.restore = None;
            backs.restore = Some((self.spawner.back(Scope::Whole), Instant::now()));
        }
        let Some((whole, used)) = backs.restore.as_mut() else {
            return Err(crate::backup::nothing_handed_in());
        };
        let reply = as_result(whole.call(request));
        *used = Instant::now();
        reply
    }

    fn restore_backup(&self, backs: &mut Backs, request: proto::RestoreBackup) -> Reply {
        if self.engine.exists() {
            return Err(vault_error(zp_vault::VaultError::AlreadyExists));
        }
        let password = Zeroizing::new(request.new_master_password.clone());
        self.with_backup(backs, request::Body::RestoreBackup(request))?;
        // The process is done with: it holds every key of the new vault.
        if let Some((mut whole, _)) = backs.restore.take() {
            self.adopt(backs, whole.as_mut(), &password)?;
        }
        self.status(backs)
    }

    /// Sets a new master password with the recovery key, which opens every
    /// domain: in a process of its own. The password domain is then unlocked
    /// here with the new password; the other domains stay as they are.
    fn reset_master_password(
        &self,
        backs: &mut Backs,
        request: proto::ResetMasterPassword,
    ) -> Reply {
        if !self.engine.exists() {
            return Err(vault_error(zp_vault::VaultError::NotFound));
        }
        let unlock = request::Body::Unlock(proto::Unlock {
            domain: proto::Domain::Password as i32,
            master_password: request.new_master_password.clone(),
        });
        let mut whole = self.spawner.back(Scope::Whole);
        as_result(whole.call(request::Body::ResetMasterPassword(request)))?;
        drop(whole);
        self.lock(backs, Some(DomainId::Password));
        as_result(self.engine.serve(unlock))?;
        self.status(backs)
    }

    /// The one-time code for a login of the page (`docs/spec/extension.md`
    /// §9). The user is verified anew for every code: the TOTP domain is
    /// locked and unlocked through the hardware key store, even if it was
    /// open, so that the extension cannot take codes without the user.
    fn bridge_totp(&self, backs: &mut Backs, request: &proto::BridgeTotp) -> Reply {
        self.engine
            .bridge_check(&request.origin, &request.top_origin, &request.item_id)?;
        self.verify_user(backs, DomainId::Totp)?;
        self.code_of_login(backs, &request.item_id)
    }

    /// The one-time code of the login being signed in to for an AI agent
    /// (`docs/spec/broker.md` §7.5), once, with the user verified anew as
    /// for the extension's codes: that is the user's approval to fill it.
    fn bridge_agent_totp(&self, backs: &mut Backs, request: &proto::BridgeAgentTotp) -> Reply {
        let login = self.engine.agent_code_for(request)?;
        self.verify_user(backs, DomainId::Totp)?;
        self.code_of_login(backs, &login)
    }

    /// The current one-time code of the TOTP entry tied to `login`.
    fn code_of_login(&self, backs: &mut Backs, login: &[u8]) -> Reply {
        let Some(worker) = backs.worker(DomainId::Totp) else {
            return Err(bad_request("no TOTP worker"));
        };
        let list = request::Body::ListItems(proto::ListItems {
            domain: proto::Domain::Totp as i32,
            query: String::new(),
        });
        let response::Body::Items(items) = as_result(worker.call(list))? else {
            return Err(bad_request("the TOTP worker gave an unexpected answer"));
        };
        for summary in items.items {
            let get = request::Body::GetItem(proto::GetItem {
                item_id: summary.item_id.clone(),
            });
            if let response::Body::Item(proto::Item {
                content: Some(proto::item::Content::Totp(info)),
                ..
            }) = as_result(worker.call(get))?
                && info.login_id.as_deref() == Some(login)
            {
                return as_result(worker.call(request::Body::TotpCode(proto::TotpCode {
                    item_id: summary.item_id,
                })));
            }
        }
        Err(proto::Error::new(
            ErrorCode::ItemNotFound,
            "no one-time code is tied to that login",
        ))
    }

    /// Verifies the user anew for one use of a hardware-bound domain: the
    /// domain is locked and unlocked through the hardware key store (Windows
    /// Hello), even if it was open, so that the extension cannot use it
    /// without the user.
    fn verify_user(&self, backs: &mut Backs, domain: DomainId) -> Result<(), proto::Error> {
        if !self.engine.has_domain(domain)? {
            return Err(proto::Error::about(
                ErrorCode::DomainUnavailable,
                convert::domain_to_proto(domain),
                format!(
                    "this vault has no {} domain (it was created without a hardware key store)",
                    convert::domain_name(domain)
                ),
            ));
        }
        let Some(worker) = backs.worker(domain) else {
            return Err(bad_request("that domain has no worker"));
        };
        if worker.unlocked(domain) {
            as_result(worker.call(request::Body::Lock(proto::Lock { domain: None })))?;
        }
        as_result(worker.call(request::Body::Unlock(proto::Unlock {
            domain: convert::domain_to_proto(domain) as i32,
            master_password: String::new(),
        })))
        .map(drop)
    }

    /// Verifies the user before an approval (`docs/spec/broker.md` §6.2):
    /// through a domain the hardware key store unlocks, locked and unlocked
    /// again (Windows Hello), and locked afterwards if it was locked before;
    /// on a device without such a domain, with the master password.
    fn verify_for_approval(
        &self,
        backs: &mut Backs,
        master_password: &str,
    ) -> Result<(), proto::Error> {
        for domain in WORKED {
            if !self.engine.has_domain(domain)? {
                continue;
            }
            let was_unlocked = backs
                .worker(domain)
                .is_some_and(|worker| worker.unlocked(domain));
            let verified = self.verify_user(backs, domain);
            if !was_unlocked
                && let Some(worker) = backs.worker(domain)
                && worker.unlocked(domain)
            {
                worker.call(request::Body::Lock(proto::Lock { domain: None }));
            }
            return verified;
        }
        self.engine.verify_master_password(master_password)
    }

    /// Approves or denies a sign-in request of an AI agent. The user is
    /// asked to verify only for an approval of a request that still waits.
    fn agent_decide(&self, backs: &mut Backs, peer: &Peer, decide: &proto::AgentDecide) -> Reply {
        let site = if decide.approve {
            self.engine.agent_may_approve(&decide.request_id)?
        } else {
            None
        };
        if let Some(site) = &site {
            let what = format!("let an AI agent sign in to {}", quoted(site));
            self.telling(backs, peer, &what, |backs| {
                self.verify_for_approval(backs, &decide.master_password)
            })?;
        }
        self.engine.agent_decide(decide, site.is_some())
    }

    /// Whether the vault has a domain the hardware key store unlocks, through
    /// which the user can be asked.
    fn has_hardware(&self) -> Result<bool, proto::Error> {
        for domain in WORKED {
            if self.engine.has_domain(domain)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Asks the user something for `peer`. If it is not a program they
    /// confirmed, they are told who wants `what`, and nothing is asked for a
    /// while after they turned it down.
    fn telling<T>(
        &self,
        backs: &mut Backs,
        peer: &Peer,
        what: &str,
        ask: impl FnOnce(&mut Backs) -> Result<T, proto::Error>,
    ) -> Result<T, proto::Error> {
        if peer.role == Role::Ui && backs.checks.confirmed(peer) {
            return ask(backs);
        }
        backs.checks.may_ask(peer.role)?;
        self.agent.set_notice(checks::notice(peer, what));
        let answer = ask(backs);
        self.agent.set_notice(String::new());
        if matches!(&answer, Err(error) if error.code == ErrorCode::UserCancelled as i32) {
            backs.checks.refused(peer.role);
        }
        answer
    }

    /// Fails if the user cannot be asked before the client does its part.
    fn can_ask(&self) -> Result<(), proto::Error> {
        if !self.has_hardware()? {
            return Err(proto::Error::new(
                ErrorCode::PasswordNeeded,
                "confirm this with the master password",
            ));
        }
        if self.needs_agent && !self.agent.is_attached() {
            return Err(proto::Error::new(
                ErrorCode::CheckNeeded,
                "this has to be confirmed (the client starts `zp-keyagent`)",
            ));
        }
        Ok(())
    }

    /// Lets `peer` have secrets of the vault only if the user confirmed that
    /// program, now or since the password domain was unlocked (ADR-0018 §2).
    fn check_program(
        &self,
        backs: &mut Backs,
        peer: &Peer,
        what: &str,
    ) -> Result<(), proto::Error> {
        if backs.checks.confirmed(peer) {
            return Ok(());
        }
        self.can_ask()?;
        self.telling(backs, peer, what, |backs| {
            self.verify_for_approval(backs, "")
        })?;
        backs.checks.confirm(peer);
        Ok(())
    }

    /// Does what the user confirms every time (ADR-0018 §1), which needs
    /// every domain of the vault: the user is verified, whatever was unlocked
    /// before, and `act` finds every domain unlocked. What was locked before
    /// is locked again.
    fn each_time(
        &self,
        backs: &mut Backs,
        peer: &Peer,
        what: &str,
        act: impl FnOnce(&mut Backs) -> Reply,
    ) -> Reply {
        if !self.engine.unlocked(DomainId::Password) {
            return Err(convert::locked(DomainId::Password));
        }
        let mut domains = Vec::new();
        for domain in WORKED {
            if self.engine.has_domain(domain)? {
                domains.push(domain);
            }
        }
        if domains.is_empty() {
            if !backs.checks.take_permit(peer) {
                self.can_ask()?;
            }
            return act(backs);
        }
        self.can_ask()?;
        let mut opened = Vec::new();
        for &domain in &domains {
            if let Some(worker) = backs.worker(domain)
                && !worker.unlocked(domain)
            {
                opened.push(domain);
            }
        }
        let verified = self.telling(backs, peer, what, |backs| {
            for (index, &domain) in domains.iter().enumerate() {
                if index == 0 || opened.contains(&domain) {
                    self.verify_user(backs, domain)?;
                }
            }
            Ok(())
        });
        let reply = verified.and_then(|()| act(backs));
        for domain in opened {
            if let Some(worker) = backs.worker(domain)
                && worker.unlocked(domain)
            {
                worker.call(request::Body::Lock(proto::Lock { domain: None }));
            }
        }
        reply
    }

    /// Unlocks a domain. Whoever knows the master password, or whom the user
    /// verified for, is confirmed with it.
    fn unlock(&self, backs: &mut Backs, peer: &Peer, unlock: proto::Unlock) -> Reply {
        let domain = convert::domain_from_proto(unlock.domain)?;
        let request = request::Body::Unlock(unlock);
        let reply = if domain == DomainId::Password || !self.engine.has_domain(domain)? {
            self.route(backs, domain, request)
        } else {
            let what = match domain {
                DomainId::Totp => "open your one-time codes",
                _ => "open your passkeys",
            };
            self.telling(backs, peer, what, |backs| {
                self.route(backs, domain, request)
            })
        }?;
        self.follow(backs);
        backs.checks.confirm(peer);
        Ok(reply)
    }

    /// Confirms `peer` with the master password, where there is no hardware
    /// key store to ask. Not where there is one: the password alone must not
    /// open what the key store guards.
    fn check(&self, backs: &mut Backs, peer: &Peer, check: &proto::Check) -> Reply {
        if self.has_hardware()? {
            return Err(bad_request(
                "this device confirms with its hardware key store",
            ));
        }
        self.engine.verify_master_password(&check.master_password)?;
        backs.checks.confirm(peer);
        backs.checks.permit(peer);
        done()
    }

    /// Shows the token of the extension's browser, or has the user confirm it
    /// for a new one (ADR-0018 §3).
    fn bridge_check(&self, backs: &mut Backs, peer: &Peer, check: &proto::BridgeCheck) -> Reply {
        let answer = |token: Vec<u8>, ticket: Vec<u8>| {
            Ok(response::Body::BridgeChecked(proto::BridgeChecked {
                token,
                ticket,
            }))
        };
        if backs.checks.show_token(peer, &check.token) {
            return answer(Vec::new(), Vec::new());
        }
        if !check.ask {
            return Err(browser_not_confirmed());
        }
        // Nothing is handed out while locked: do not ask for nothing.
        if !self.engine.unlocked(DomainId::Password) {
            return Err(convert::locked(DomainId::Password));
        }
        if self.has_hardware()? {
            self.can_ask()?;
            let what = "use the logins of your vault until you close the browser";
            self.telling(backs, peer, what, |backs| {
                self.verify_for_approval(backs, "")
            })?;
            return answer(backs.checks.new_token(peer)?, Vec::new());
        }
        match backs.checks.redeem(&check.ticket) {
            Ticket::Confirmed => answer(backs.checks.new_token(peer)?, Vec::new()),
            Ticket::Waits => answer(Vec::new(), check.ticket.clone()),
            Ticket::Unknown => {
                backs.checks.may_ask(peer.role)?;
                answer(Vec::new(), backs.checks.wait()?)
            }
        }
    }

    /// The user's answer for the extension that waits.
    fn bridge_admit(&self, backs: &mut Backs, admit: &proto::BridgeAdmit) -> Reply {
        if !backs.checks.waits() {
            return Err(proto::Error::new(
                ErrorCode::InvalidInput,
                "no browser waits to be confirmed",
            ));
        }
        if admit.admit {
            self.engine.verify_master_password(&admit.master_password)?;
        }
        backs.checks.answer(admit.admit);
        done()
    }

    /// An item, for a program that may have it.
    fn get_item(&self, backs: &mut Backs, peer: &Peer, get: proto::GetItem) -> Reply {
        let domain = self.engine.item_domain(&get.item_id)?;
        let reply = self.route(backs, domain, request::Body::GetItem(get))?;
        // The answer for a one-time code or a passkey has no secret in it.
        if let response::Body::Item(item) = &reply {
            let title = match &item.content {
                Some(proto::item::Content::Login(login)) => &login.title,
                Some(proto::item::Content::Note(note)) => &note.title,
                _ => return Ok(reply),
            };
            self.check_program(backs, peer, &format!("read {}", quoted(title)))?;
        }
        Ok(reply)
    }

    /// Before an item is changed or deleted: a program that may not read it
    /// must not change where its password goes either.
    fn check_change(
        &self,
        backs: &mut Backs,
        peer: &Peer,
        item_id: &[u8],
        verb: &str,
    ) -> Result<(), proto::Error> {
        if backs.checks.confirmed(peer) {
            return Ok(());
        }
        let domain = self.engine.item_domain(item_id)?;
        let get = request::Body::GetItem(proto::GetItem {
            item_id: item_id.to_vec(),
        });
        let what = match self.route(backs, domain, get)? {
            response::Body::Item(item) => match item.content {
                Some(proto::item::Content::Login(login)) => quoted(&login.title),
                Some(proto::item::Content::Note(note)) => quoted(&note.title),
                Some(proto::item::Content::Totp(totp)) => {
                    format!("the one-time code of {}", quoted(&totp.issuer))
                }
                Some(proto::item::Content::Passkey(passkey)) => {
                    format!("the passkey for {}", quoted(&passkey.rp_id))
                }
                None => "an item".to_owned(),
            },
            _ => "an item".to_owned(),
        };
        self.check_program(backs, peer, &format!("{verb} {what}"))
    }

    /// A one-time code, for a program that may have it.
    fn totp_code(&self, backs: &mut Backs, peer: &Peer, code: proto::TotpCode) -> Reply {
        // What is locked comes first: unlocking confirms the program too.
        if backs.totp.unlocked(DomainId::Totp) {
            self.check_program(backs, peer, "show a one-time code")?;
        }
        self.route(backs, DomainId::Totp, request::Body::TotpCode(code))
    }

    /// Makes a passkey for the page (`docs/spec/passkey.md` §9): checked
    /// here first, so that the user is not asked for a request that cannot
    /// succeed, then made in the passkey worker after the user is verified.
    fn passkey_create(&self, backs: &mut Backs, create: proto::PasskeyCreate) -> Reply {
        crate::passkey::check_create(&create)?;
        backs.choice = None;
        self.verify_user(backs, DomainId::Passkey)?;
        self.route(
            backs,
            DomainId::Passkey,
            request::Body::PasskeyCreate(create),
        )
    }

    /// Signs for the page with one of its passkeys. The user is verified for
    /// every request, except the one that answers a choice the user was just
    /// verified for.
    fn passkey_get(&self, backs: &mut Backs, get: proto::PasskeyGet) -> Reply {
        crate::passkey::check_get(&get)?;
        let answers = backs
            .choice
            .take()
            .is_some_and(|choice| choice.answered_by(&get));
        if !answers {
            self.verify_user(backs, DomainId::Passkey)?;
        }
        let mut reply = self.route(
            backs,
            DomainId::Passkey,
            request::Body::PasskeyGet(get.clone()),
        );
        if answers && matches!(&reply, Err(error) if error.code == ErrorCode::Locked as i32) {
            // The domain locked itself while the user chose: ask again.
            self.verify_user(backs, DomainId::Passkey)?;
            reply = self.route(
                backs,
                DomainId::Passkey,
                request::Body::PasskeyGet(get.clone()),
            );
        }
        if let Ok(response::Body::PasskeyChoices(choices)) = &reply {
            backs.choice = Some(PendingChoice {
                request: get,
                choices: choices
                    .choices
                    .iter()
                    .map(|choice| choice.credential_id.clone())
                    .collect(),
                expires: Instant::now() + CHOICE_TIME,
            });
        }
        reply
    }

    /// Forgets what was confirmed if the password domain was locked or
    /// unlocked since.
    fn follow(&self, backs: &mut Backs) {
        let unlocked = self.engine.unlocked(DomainId::Password);
        backs.checks.follow(unlocked);
    }

    fn dispatch(&self, backs: &mut Backs, peer: &Peer, request: request::Body) -> Reply {
        // The domain may have locked itself since the last request.
        self.follow(backs);
        if uses_token(&request) {
            self.check_bridge(backs, peer)?;
        }
        // Whoever sets the master password knows it.
        let sets_password = matches!(
            &request,
            request::Body::CreateVault(_)
                | request::Body::RecoverVault(_)
                | request::Body::RestoreBackup(_)
                | request::Body::ResetMasterPassword(_)
        );
        let reply = self.answer(backs, peer, request)?;
        self.follow(backs);
        if sets_password {
            backs.checks.confirm(peer);
        }
        Ok(reply)
    }

    /// Lets the extension have secrets only with the token of its browser. A
    /// program of the user interface that asks what the extension asks is
    /// confirmed like for its own requests.
    fn check_bridge(&self, backs: &mut Backs, peer: &Peer) -> Result<(), proto::Error> {
        if !self.engine.unlocked(DomainId::Password) {
            // Says so, or that there is no vault.
            return Ok(());
        }
        if peer.role != Role::Bridge {
            return self.check_program(backs, peer, "use your logins");
        }
        if backs.checks.bridge_confirmed(peer) {
            Ok(())
        } else {
            Err(browser_not_confirmed())
        }
    }

    fn answer(&self, backs: &mut Backs, peer: &Peer, request: request::Body) -> Reply {
        use request::Body;
        match request {
            Body::Status(_) => self.status(backs),
            Body::CreateVault(request) => self.create_vault(backs, request),
            Body::RecoverVault(request) => self.recover_vault(backs, request),
            Body::Unlock(unlock) => self.unlock(backs, peer, unlock),
            Body::Check(check) => self.check(backs, peer, &check),
            Body::BridgeCheck(check) => self.bridge_check(backs, peer, &check),
            Body::BridgeAdmit(admit) => self.bridge_admit(backs, &admit),
            Body::Lock(lock) => {
                let domain = lock.domain.map(convert::domain_from_proto).transpose()?;
                // Says so if there is no vault.
                let reply = as_result(self.engine.serve(Body::Status(proto::Status {})))?;
                if let response::Body::Status(status) = reply
                    && !status.vault_exists
                {
                    return Err(vault_error(zp_vault::VaultError::NotFound));
                }
                self.lock(backs, domain);
                done()
            }
            Body::ListItems(list) => {
                let domain = convert::domain_from_proto(list.domain)?;
                self.route(backs, domain, Body::ListItems(list))
            }
            Body::GetItem(get) => self.get_item(backs, peer, get),
            Body::DeleteItem(delete) => {
                self.check_change(backs, peer, &delete.item_id, "delete")?;
                let domain = self.engine.item_domain(&delete.item_id)?;
                self.route(backs, domain, Body::DeleteItem(delete))
            }
            Body::AddItem(add) => {
                let domain = domain_of_new(add.item.as_ref());
                self.route(backs, domain, Body::AddItem(add))
            }
            Body::UpdateItem(update) => {
                self.check_change(backs, peer, &update.item_id, "change")?;
                let domain = domain_of_new(update.item.as_ref());
                self.route(backs, domain, Body::UpdateItem(update))
            }
            Body::TotpCode(code) => self.totp_code(backs, peer, code),
            Body::BridgeTotp(totp) => self.bridge_totp(backs, &totp),
            Body::BridgeAgentTotp(totp) => self.bridge_agent_totp(backs, &totp),
            Body::PasskeyCreate(create) => self.passkey_create(backs, create),
            Body::PasskeyGet(get) => self.passkey_get(backs, get),
            Body::AgentDecide(decide) => self.agent_decide(backs, peer, &decide),
            Body::SetUpDomain(set_up) => self.set_up_domain(backs, set_up),
            Body::CreateRecoveryKit(kit) => {
                if self.engine.has_recovery_kit()? && !kit.replace {
                    return Err(proto::Error::new(
                        ErrorCode::RecoveryKitExists,
                        "a recovery kit already exists; replacing it invalidates the old recovery key",
                    ));
                }
                self.each_time(backs, peer, "make a recovery kit", |backs| {
                    let mut whole = self.whole_with_keys(backs)?;
                    as_result(whole.call(Body::CreateRecoveryKit(kit)))
                })
            }
            body @ (Body::PutBackup(_) | Body::OpenBackup(_)) => self.with_backup(backs, body),
            Body::RestoreBackup(restore) => self.restore_backup(backs, restore),
            Body::ResetMasterPassword(reset) => self.reset_master_password(backs, reset),
            // Every vault key at once: in the process for the whole vault.
            body @ Body::ExportVault(_) => {
                self.each_time(backs, peer, "export your whole vault", |backs| {
                    let mut whole = self.whole_with_keys(backs)?;
                    as_result(whole.call(body))
                })
            }
            body @ Body::ImportExport(_) => {
                let mut whole = self.whole_with_keys(backs)?;
                as_result(whole.call(body))
            }
            Body::RevokeDevice(revoke) => {
                self.engine
                    .check_revocable(&revoke.device_id, revoke.even_without_keys)?;
                self.each_time(backs, peer, "revoke a device of your vault", |backs| {
                    let mut whole = self.whole_with_keys(backs)?;
                    // The keys of every domain are replaced; each holder
                    // follows from the vault file with its next use.
                    as_result(whole.call(Body::RevokeDevice(revoke)))
                })
            }
            Body::PairOffer(offer) => {
                // What is wrong with the request comes before what is locked.
                if offer
                    .hints
                    .iter()
                    .any(|hint| hint.parse::<std::net::SocketAddr>().is_err())
                {
                    return Err(bad_request("a hint is not an address and a port"));
                }
                // A new offer replaces one that is still waiting.
                backs.offer = None;
                let what = "add a device to your vault, or give it keys";
                self.each_time(backs, peer, what, |backs| {
                    let mut whole = self.whole_with_keys(backs)?;
                    let reply = as_result(whole.call(Body::PairOffer(offer)))?;
                    if let response::Body::PairOffered(offered) = &reply {
                        let lifetime = Duration::from_secs(u64::from(offered.lifetime_secs));
                        backs.offer = Some((whole, Instant::now() + lifetime + OFFER_GRACE));
                    }
                    Ok(reply)
                })
            }
            Body::Shutdown(_) => {
                self.lock(backs, None);
                done()
            }
            Body::Hello(_) => Err(bad_request("Hello was already sent")),
            // These start a relay and do not arrive here.
            Body::PairAdmit(_)
            | Body::PairJoin(_)
            | Body::PairReceiveKeys(_)
            | Body::KeyAgentAttach(_) => Err(bad_request("this request needs a relay")),
            // The password domain, the registry, the sync requests, and what
            // this daemon does not answer at all.
            request => as_result(self.engine.serve(request)),
        }
    }

    fn pair_admit(&self, relay: RelayEnd) -> Reply {
        let mut backs = self.backs();
        // The offer is used up, whatever happens next.
        let Some((mut whole, _)) = backs.offer.take() else {
            return Err(proto::Error::new(
                ErrorCode::InvalidInput,
                "no pairing offer is waiting; create a new one",
            ));
        };
        as_result(whole.relay(request::Body::PairAdmit(proto::PairAdmit {}), relay))
    }

    /// Takes in the TOTP and passkey keys of the device at the other end
    /// (ADR-0011): in a process for the whole vault that holds the domains
    /// this device has (a domain it has gains keys under its slot key), which
    /// then hands the hardware-bound domains to their workers.
    fn pair_receive_keys(&self, receive: proto::PairReceiveKeys, relay: RelayEnd) -> Reply {
        let mut backs = self.backs();
        let mut whole = self.whole_with_keys(&mut backs)?;
        let reply = as_result(whole.relay(request::Body::PairReceiveKeys(receive), relay))?;
        for worked in WORKED {
            if self.engine.has_domain(worked)? {
                self.hand_to_worker(&mut backs, whole.as_mut(), worked);
            }
        }
        Ok(reply)
    }

    fn pair_join(&self, peer: &Peer, join: proto::PairJoin, relay: RelayEnd) -> Reply {
        let mut backs = self.backs();
        if self.engine.exists() {
            return Err(vault_error(zp_vault::VaultError::AlreadyExists));
        }
        let mut whole = self.spawner.back(Scope::Whole);
        let password = Zeroizing::new(join.master_password.clone());
        let reply = as_result(whole.relay(request::Body::PairJoin(join), relay))?;
        self.adopt(&mut backs, whole.as_mut(), &password)?;
        self.follow(&mut backs);
        backs.checks.confirm(peer);
        Ok(reply)
    }
}

fn browser_not_confirmed() -> proto::Error {
    proto::Error::new(
        ErrorCode::CheckNeeded,
        "confirm in ZeroPass that this browser may use your logins",
    )
}

/// Whether the extension needs the token of its browser for `request`
/// (ADR-0018 §3). Not for the titles and user names of a page's logins, nor
/// for what the user confirms every time anyway.
fn uses_token(request: &request::Body) -> bool {
    matches!(
        request,
        request::Body::BridgeFill(_)
            | request::Body::BridgeSave(_)
            | request::Body::BridgeUpdate(_)
            | request::Body::BridgeCompare(_)
            | request::Body::BridgeAgentStart(_)
            | request::Body::BridgeAgentNext(_)
            | request::Body::BridgeAgentFill(_)
            | request::Body::BridgeAgentTotp(_)
            | request::Body::BridgeAgentEnd(_)
    )
}

/// Whether a connection with `role` may make `request` (`docs/spec/ipc.md` §5).
fn permitted(role: Role, request: &request::Body) -> bool {
    match role {
        // Only the key agent may offer to answer for the hardware key store:
        // signatures from anyone else would open the hardware-bound domains
        // without the user.
        Role::Ui => !matches!(
            request,
            request::Body::KeyAgentAttach(_) | request::Body::BridgeCheck(_)
        ),
        // The sync daemon moves ciphertext in and out, and nothing else.
        Role::Sync => {
            matches!(request, request::Body::Status(_)) || crate::sync::is_sync_request(request)
        }
        // The browser extension's bridge: the logins of a page, one at a
        // time (`docs/spec/extension.md` §4).
        Role::Bridge => matches!(
            request,
            request::Body::Status(_)
                | request::Body::BridgeFind(_)
                | request::Body::BridgeCheck(_)
                | request::Body::BridgeFill(_)
                | request::Body::BridgeTotp(_)
                | request::Body::BridgeSave(_)
                | request::Body::BridgeUpdate(_)
                | request::Body::BridgeCompare(_)
                | request::Body::BridgeAgentFill(_)
                | request::Body::BridgeAgentStart(_)
                | request::Body::BridgeAgentNext(_)
                | request::Body::BridgeAgentTotp(_)
                | request::Body::BridgeAgentEnd(_)
                | request::Body::PasskeyCreate(_)
                | request::Body::PasskeyGet(_)
        ),
        // The agent broker: the logins of a site without their secrets, and
        // sign-in requests for the user to answer (`docs/spec/broker.md` §9).
        // Nothing it may ask is answered with a secret.
        Role::Broker => matches!(
            request,
            request::Body::Status(_)
                | request::Body::AgentLogins(_)
                | request::Body::AgentRequestLogin(_)
                | request::Body::AgentRequestStatus(_)
                | request::Body::AgentCancel(_)
        ),
        // The key agent only answers.
        Role::KeyAgent => matches!(request, request::Body::KeyAgentAttach(_)),
        Role::Unspecified => false,
    }
}

fn denied() -> response::Body {
    response::Body::Error(proto::Error::new(
        ErrorCode::Denied,
        "this client is not allowed to make that request",
    ))
}

impl Handler for Front {
    fn handle(&self, peer: &Peer, request: request::Body) -> response::Body {
        if !permitted(peer.role, &request) {
            return denied();
        }
        let mut backs = self.backs();
        self.dispatch(&mut backs, peer, request)
            .unwrap_or_else(response::Body::Error)
    }

    fn starts_relay(&self, request: &request::Body) -> bool {
        matches!(
            request,
            request::Body::PairAdmit(_)
                | request::Body::PairJoin(_)
                | request::Body::PairReceiveKeys(_)
                | request::Body::KeyAgentAttach(_)
        )
    }

    fn relay(&self, peer: &Peer, request: request::Body, relay: RelayEnd) -> response::Body {
        if !permitted(peer.role, &request) {
            return denied();
        }
        let outcome = match request {
            request::Body::PairAdmit(_) => self.pair_admit(relay),
            request::Body::PairJoin(join) => self.pair_join(peer, join, relay),
            request::Body::PairReceiveKeys(receive) => self.pair_receive_keys(receive, relay),
            // Not behind the lock: the agent stays attached while requests
            // are answered, and answers their questions.
            request::Body::KeyAgentAttach(_) => Ok(self.agent.attach(relay)),
            _ => Err(bad_request("not a relay request")),
        };
        outcome.unwrap_or_else(response::Body::Error)
    }

    fn rejected(&self, process: &PeerProcess) {
        let who = process.executable.as_deref().map_or_else(
            || "an unidentified process".to_owned(),
            |path| path.display().to_string(),
        );
        log(&format!("refused a connection from {who}"));
    }
}

#[cfg(test)]
mod tests;
