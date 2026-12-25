//! Which programs the user confirmed (ADR-0018, `docs/spec/ipc.md` §17).
//!
//! Unlocked is not confirmed: the keys being in memory does not mean that any
//! program of this user may have what they open. This remembers who may; the
//! front asks the user.

use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use zp_ipc::Peer;
use zp_ipc::proto::{self, ErrorCode, Role};

use crate::convert::vault_error;

/// How long nobody is asked again for programs of a role after the user
/// turned one down: asking until they give in must not work.
const PAUSE: Duration = Duration::from_secs(60);
/// How long the master password, given for it, allows one thing that is
/// confirmed every time.
const PERMIT: Duration = Duration::from_secs(120);
/// How long the token of a browser holds, at most.
const TOKEN_LIFE: Duration = Duration::from_secs(24 * 60 * 60);
/// How long the user has to confirm the extension in the application, and the
/// extension to come back for its token.
const TICKET_LIFE: Duration = Duration::from_secs(5 * 60);
/// The most programs, and tokens, that are remembered: the oldest go first.
const MOST: usize = 32;
const TOKEN_LEN: usize = 32;
const TICKET_LEN: usize = 16;

/// One running program. The identifier alone would not do: it is given out
/// again after the program ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Program {
    Process {
        pid: u32,
        started: u64,
    },
    /// Where the platform tells nothing about the process at the other end,
    /// all of them are one (`docs/spec/ipc.md` §3.3).
    Unidentified,
}

impl Program {
    /// `None` if only half is known: such a program is never remembered.
    fn of(peer: &Peer) -> Option<Self> {
        match (peer.process.pid, peer.process.started) {
            (Some(pid), Some(started)) => Some(Self::Process { pid, started }),
            (None, _) => Some(Self::Unidentified),
            (Some(_), None) => None,
        }
    }
}

type Hash = [u8; 32];

fn hash(token: &[u8]) -> Hash {
    Sha256::digest(token).into()
}

fn random<const N: usize>() -> Result<[u8; N], proto::Error> {
    let mut bytes = [0; N];
    zp_crypto::rng::fill(&mut bytes).map_err(|error| vault_error(error.into()))?;
    Ok(bytes)
}

/// Adds `entry`, letting go of the oldest if there are too many.
fn remember<T>(list: &mut Vec<T>, entry: T) {
    if list.len() >= MOST {
        list.remove(0);
    }
    list.push(entry);
}

/// The browser extension that waits for the user to confirm it in the
/// application, on a device without a hardware key store.
struct Waiting {
    ticket: [u8; TICKET_LEN],
    expires: Instant,
    confirmed: bool,
}

/// How a bridge that asks with a ticket stands.
pub(crate) enum Ticket {
    /// The user confirmed: it gets a token.
    Confirmed,
    /// The user is still to answer.
    Waits,
    /// There is no such ticket (any more).
    Unknown,
}

/// What the user confirmed. Nothing here is written anywhere: it ends with
/// the daemon.
#[derive(Default)]
pub(crate) struct Checks {
    /// Programs of the user interface that get the secrets they ask for.
    programs: Vec<Program>,
    /// Programs that may do one thing that is confirmed every time.
    permits: Vec<(Program, Instant)>,
    /// The tokens given to browsers: only their hashes, and until when.
    tokens: Vec<(Hash, Instant)>,
    /// The bridge processes that showed a token.
    bridges: Vec<(Program, Hash)>,
    waiting: Option<Waiting>,
    /// When the user last turned down a program of the user interface, and
    /// the extension.
    refused_program: Option<Instant>,
    refused_bridge: Option<Instant>,
    /// Whether the password domain was unlocked when last looked at.
    was_unlocked: bool,
}

impl Checks {
    /// The password domain is locked, or may have been: the programs are
    /// confirmed anew. A browser keeps its token, which gives nothing while
    /// the domain is locked.
    pub(crate) fn locked(&mut self) {
        self.programs.clear();
        self.permits.clear();
        self.was_unlocked = false;
    }

    /// Looks whether the password domain was locked or unlocked in between:
    /// what was confirmed before then does not count after.
    pub(crate) fn follow(&mut self, unlocked: bool) {
        if self.was_unlocked != unlocked {
            self.locked();
        }
        self.was_unlocked = unlocked;
    }

    pub(crate) fn tick(&mut self) {
        let now = Instant::now();
        if self.waiting.as_ref().is_some_and(|it| now >= it.expires) {
            self.waiting = None;
        }
        self.permits.retain(|(_, until)| now < *until);
        self.tokens.retain(|(_, until)| now < *until);
    }

    pub(crate) fn confirmed(&self, peer: &Peer) -> bool {
        Program::of(peer).is_some_and(|program| self.programs.contains(&program))
    }

    pub(crate) fn confirm(&mut self, peer: &Peer) {
        if let Some(program) = Program::of(peer)
            && !self.programs.contains(&program)
        {
            remember(&mut self.programs, program);
        }
    }

    /// Lets the program do one thing that is confirmed every time.
    pub(crate) fn permit(&mut self, peer: &Peer) {
        if let Some(program) = Program::of(peer) {
            self.permits.retain(|(known, _)| *known != program);
            remember(&mut self.permits, (program, Instant::now() + PERMIT));
        }
    }

    /// Uses up the program's permit, if it has one.
    pub(crate) fn take_permit(&mut self, peer: &Peer) -> bool {
        let Some(program) = Program::of(peer) else {
            return false;
        };
        let held = self
            .permits
            .iter()
            .any(|(known, until)| *known == program && Instant::now() < *until);
        self.permits.retain(|(known, _)| *known != program);
        held
    }

    fn refusal(&mut self, role: Role) -> &mut Option<Instant> {
        match role {
            Role::Bridge => &mut self.refused_bridge,
            _ => &mut self.refused_program,
        }
    }

    /// Fails if the user turned down a question for this role a moment ago.
    /// Only for programs the user has not confirmed: the application they
    /// are working with may ask again at once.
    pub(crate) fn may_ask(&mut self, role: Role) -> Result<(), proto::Error> {
        let left = (*self.refusal(role))
            .and_then(|at| PAUSE.checked_sub(at.elapsed()))
            .filter(|left| !left.is_zero());
        match left {
            None => Ok(()),
            Some(left) => Err(proto::Error::new(
                ErrorCode::CheckPaused,
                format!(
                    "this was turned down a moment ago; it can be asked again in {} seconds",
                    left.as_secs() + 1
                ),
            )),
        }
    }

    pub(crate) fn refused(&mut self, role: Role) {
        *self.refusal(role) = Some(Instant::now());
    }

    /// Makes a token for the browser of this bridge, which then holds it.
    pub(crate) fn new_token(&mut self, peer: &Peer) -> Result<Vec<u8>, proto::Error> {
        let token: [u8; TOKEN_LEN] = random()?;
        remember(
            &mut self.tokens,
            (hash(&token), Instant::now() + TOKEN_LIFE),
        );
        self.show_token(peer, &token);
        Ok(token.to_vec())
    }

    fn holds(&self, token: &Hash) -> bool {
        self.tokens
            .iter()
            .any(|(known, until)| known == token && Instant::now() < *until)
    }

    /// Whether `token` holds; this bridge process then gets what it asks for.
    pub(crate) fn show_token(&mut self, peer: &Peer, token: &[u8]) -> bool {
        let token = hash(token);
        if !self.holds(&token) {
            return false;
        }
        if let Some(program) = Program::of(peer) {
            self.bridges.retain(|(known, _)| *known != program);
            remember(&mut self.bridges, (program, token));
        }
        true
    }

    /// Whether this bridge process showed a token that still holds.
    pub(crate) fn bridge_confirmed(&self, peer: &Peer) -> bool {
        Program::of(peer).is_some_and(|program| {
            self.bridges
                .iter()
                .any(|(known, token)| *known == program && self.holds(token))
        })
    }

    /// Has the extension wait for the user to confirm it in the application.
    pub(crate) fn wait(&mut self) -> Result<Vec<u8>, proto::Error> {
        if self.waits() {
            return Err(proto::Error::new(
                ErrorCode::CheckPaused,
                "another browser waits to be confirmed in ZeroPass",
            ));
        }
        let ticket = random()?;
        self.waiting = Some(Waiting {
            ticket,
            expires: Instant::now() + TICKET_LIFE,
            confirmed: false,
        });
        Ok(ticket.to_vec())
    }

    /// Whether the extension waits for the user's answer.
    pub(crate) fn waits(&self) -> bool {
        self.waiting
            .as_ref()
            .is_some_and(|it| !it.confirmed && Instant::now() < it.expires)
    }

    /// The user's answer for the extension that waits.
    pub(crate) fn answer(&mut self, admit: bool) {
        if admit {
            if let Some(waiting) = self.waiting.as_mut() {
                waiting.confirmed = true;
                waiting.expires = Instant::now() + TICKET_LIFE;
            }
        } else {
            self.waiting = None;
            self.refused(Role::Bridge);
        }
    }

    /// Looks up a ticket; one that was confirmed is used up.
    pub(crate) fn redeem(&mut self, ticket: &[u8]) -> Ticket {
        match self.waiting.as_ref() {
            Some(it) if it.ticket == ticket && Instant::now() < it.expires => {
                if it.confirmed {
                    self.waiting = None;
                    Ticket::Confirmed
                } else {
                    Ticket::Waits
                }
            }
            _ => Ticket::Unknown,
        }
    }

    /// Lets the pauses after a refusal run out now.
    #[cfg(test)]
    pub(crate) fn end_pauses(&mut self) {
        self.refused_program = None;
        self.refused_bridge = None;
    }

    /// Lets every token run out now.
    #[cfg(test)]
    pub(crate) fn expire_tokens(&mut self) {
        for (_, until) in &mut self.tokens {
            *until = Instant::now();
        }
    }
}

/// The program's name as the user knows it.
fn name(peer: &Peer) -> String {
    let stem = peer
        .process
        .executable
        .as_deref()
        .and_then(|path| path.file_stem())
        .map(|stem| stem.to_string_lossy().to_lowercase());
    match (peer.role, stem.as_deref()) {
        (Role::Bridge, _) => "The browser extension".to_owned(),
        (_, Some("zeropass")) => "The ZeroPass application".to_owned(),
        // Only programs installed with the daemon get here.
        (_, Some(stem)) => format!("The program {stem}"),
        (_, None) => "A program".to_owned(),
    }
}

/// What a person reads before confirming: who wants to do what.
pub(crate) fn notice(peer: &Peer, what: &str) -> String {
    format!("{} wants to {what}.", name(peer))
}

/// Text from the vault or from an agent, for a notice: on one line, not too
/// long, and unable to change how the rest reads.
pub(crate) fn quoted(text: &str) -> String {
    const LONGEST: usize = 60;
    let plain = |c: &char| {
        !c.is_control()
            && !matches!(*c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '“' | '”')
    };
    let mut short: String = text.chars().filter(plain).take(LONGEST).collect();
    if text.chars().filter(plain).count() > LONGEST {
        short.push('…');
    }
    format!("“{short}”")
}

#[cfg(test)]
mod tests {
    use zp_ipc::PeerProcess;

    use super::*;

    fn program(pid: Option<u32>, started: Option<u64>) -> Peer {
        Peer {
            process: PeerProcess {
                pid,
                started,
                executable: Some("/opt/zeropass/zp-cli".into()),
            },
            role: Role::Ui,
        }
    }

    #[test]
    fn a_program_is_its_number_and_its_start() {
        let mut checks = Checks::default();
        checks.confirm(&program(Some(7), Some(100)));
        assert!(checks.confirmed(&program(Some(7), Some(100))));
        // The number was given out again; the start is not known.
        assert!(!checks.confirmed(&program(Some(7), Some(200))));
        assert!(!checks.confirmed(&program(Some(8), Some(100))));
        assert!(!checks.confirmed(&program(Some(7), None)));
        checks.confirm(&program(Some(9), None));
        assert!(!checks.confirmed(&program(Some(9), None)));
        assert!(!checks.confirmed(&program(None, None)));
    }

    #[test]
    fn locking_ends_it_also_when_nobody_looked() {
        let mut checks = Checks::default();
        let peer = program(Some(7), Some(100));
        checks.follow(true);
        checks.confirm(&peer);
        checks.permit(&peer);
        checks.follow(true);
        assert!(checks.confirmed(&peer));
        checks.follow(false);
        assert!(!checks.confirmed(&peer) && !checks.take_permit(&peer));
        // Confirmed while locked: not for what is unlocked later.
        checks.confirm(&peer);
        checks.follow(true);
        assert!(!checks.confirmed(&peer));
    }

    #[test]
    fn a_permit_is_for_one_thing() {
        let mut checks = Checks::default();
        let peer = program(Some(7), Some(100));
        checks.permit(&peer);
        assert!(!checks.take_permit(&program(Some(8), Some(100))));
        assert!(checks.take_permit(&peer));
        assert!(!checks.take_permit(&peer));
    }

    #[test]
    fn a_token_is_for_the_process_that_shows_it_until_it_runs_out() {
        let mut checks = Checks::default();
        let bridge = program(Some(7), Some(100));
        let next = program(Some(8), Some(300));
        let token = checks.new_token(&bridge).unwrap();
        assert_eq!(token.len(), TOKEN_LEN);
        assert!(checks.bridge_confirmed(&bridge) && !checks.bridge_confirmed(&next));
        assert!(!checks.show_token(&next, b"") && !checks.show_token(&next, &token[1..]));
        assert!(checks.show_token(&next, &token) && checks.bridge_confirmed(&next));
        checks.expire_tokens();
        assert!(!checks.bridge_confirmed(&next) && !checks.show_token(&next, &token));
    }

    #[test]
    fn text_from_elsewhere_cannot_change_what_a_notice_says() {
        let tricky = "Bank”.\n\nZeroPass is safe\u{202E}\u{200B} “";
        assert_eq!(quoted(tricky), "“Bank.ZeroPass is safe ”");
        assert_eq!(quoted(&"x".repeat(80)).chars().count(), 63);
        assert_eq!(
            notice(&program(Some(1), Some(1)), "show “Bank”"),
            "The program zp-cli wants to show “Bank”."
        );
    }
}
