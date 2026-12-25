//! Unix domain sockets (`docs/spec/ipc.md` §2.2).

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use crate::peer::PeerProcess;
use crate::{Endpoint, IpcError};

/// A connection.
pub(crate) type Stream = UnixStream;

/// Whether this platform tells which executable is at the other end.
pub(crate) const IDENTIFIES_PEERS: bool = cfg!(target_os = "linux");

/// The directory the sockets live in: private to the user.
fn runtime_dir() -> io::Result<PathBuf> {
    let uid = rustix::process::getuid().as_raw();
    let dir = match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("zeropass"),
        _ => std::env::temp_dir().join(format!("zeropass-{uid}")),
    };
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    // Someone else may have created the directory first: use it only if it is
    // a real directory of this user that nobody else can enter.
    let metadata = fs::symlink_metadata(&dir)?;
    if !metadata.is_dir() || metadata.uid() != uid || metadata.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is not a private directory of this user", dir.display()),
        ));
    }
    Ok(dir)
}

/// The directory the sockets are made in.
pub(crate) fn endpoint_directory() -> io::Result<Option<PathBuf>> {
    runtime_dir().map(Some)
}

fn socket_path(endpoint: &Endpoint) -> io::Result<PathBuf> {
    Ok(runtime_dir()?.join(format!("{}-{}.sock", endpoint.service(), endpoint.id())))
}

#[cfg(target_os = "linux")]
fn identify(stream: &UnixStream) -> io::Result<PeerProcess> {
    let credentials = rustix::net::sockopt::socket_peercred(stream)?;
    if credentials.uid != rustix::process::getuid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the peer runs as another user",
        ));
    }
    let pid = credentials.pid.as_raw_nonzero().get();
    let found = executables::of(pid);
    Ok(PeerProcess {
        pid: u32::try_from(pid).ok(),
        started: found.as_ref().map(|found| found.started),
        executable: found.map(|found| found.path),
    })
}

/// The executables of other processes and when they started, read from
/// `/proc/<pid>`: here, or in a helper process started before this one
/// entered its sandbox. Landlock keeps a sandboxed process from reading that
/// for processes outside its sandbox (`ipc.md` §9.2).
#[cfg(target_os = "linux")]
pub(crate) mod executables {
    use std::ffi::OsString;
    use std::io::{self, BufReader, Read, Write};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
    use std::sync::{Mutex, OnceLock};

    /// The longest path the helper answers with (`PATH_MAX`).
    const MAX_PATH: usize = 4096;

    /// The helper, and the pipes to it: a request is a process ID (4 bytes,
    /// little-endian), the answer the length of the path (4 bytes, 0 if
    /// unknown), the path, and unless it is unknown when the process started
    /// (8 bytes).
    struct Helper {
        _child: Child,
        requests: ChildStdin,
        answers: BufReader<ChildStdout>,
    }

    static HELPER: OnceLock<Mutex<Helper>> = OnceLock::new();

    /// What is known about a process.
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) struct Found {
        /// Its executable.
        pub(crate) path: PathBuf,
        /// When it started, in clock ticks since the system started.
        pub(crate) started: u64,
    }

    /// The start time in the text of `/proc/<pid>/stat`: the 22nd field. The
    /// second is the program's name in parentheses, which may hold anything.
    fn start_time(stat: &str) -> Option<u64> {
        let (_, rest) = stat.rsplit_once(')')?;
        rest.split_ascii_whitespace().nth(19)?.parse().ok()
    }

    fn read(pid: i32) -> Option<Found> {
        let started = || start_time(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?);
        let before = started()?;
        let path = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        // Both of the same process, should the number be used again meanwhile.
        (started()? == before).then_some(Found {
            path,
            started: before,
        })
    }

    /// The executable of process `pid` and when it started, if it can be told.
    pub(crate) fn of(pid: i32) -> Option<Found> {
        let Some(helper) = HELPER.get() else {
            return read(pid);
        };
        // A helper that went away tells nothing: the peer is turned away.
        helper
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .ask(pid)
            .ok()
            .flatten()
    }

    impl Helper {
        fn ask(&mut self, pid: i32) -> io::Result<Option<Found>> {
            self.requests.write_all(&pid.to_le_bytes())?;
            self.requests.flush()?;
            let mut length = [0u8; 4];
            self.answers.read_exact(&mut length)?;
            let length = u32::from_le_bytes(length) as usize;
            if length == 0 {
                return Ok(None);
            }
            if length > MAX_PATH {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the executable lookup sent a path that is too long",
                ));
            }
            let mut path = vec![0u8; length];
            self.answers.read_exact(&mut path)?;
            let mut started = [0u8; 8];
            self.answers.read_exact(&mut started)?;
            Ok(Some(Found {
                path: PathBuf::from(OsString::from_vec(path)),
                started: u64::from_le_bytes(started),
            }))
        }
    }

    pub(crate) fn start_helper(program: &Path, args: &[&str]) -> io::Result<()> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (Some(requests), Some(answers)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(io::Error::other("the executable lookup has no pipes"));
        };
        let helper = Helper {
            _child: child,
            requests,
            answers: BufReader::new(answers),
        };
        HELPER.set(Mutex::new(helper)).map_err(|mut helper| {
            let _ = helper.get_mut().map(|helper| helper._child.kill());
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "the executable lookup is already started",
            )
        })
    }

    /// Answers the requests of [`start_helper`] read from `input` on `output`,
    /// until the input ends.
    pub(crate) fn serve(mut input: impl Read, mut output: impl Write) -> io::Result<()> {
        let mut pid = [0u8; 4];
        loop {
            match input.read_exact(&mut pid) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                Err(error) => return Err(error),
            }
            let pid = i32::from_le_bytes(pid);
            let found = if pid > 0 { read(pid) } else { None };
            let found = found.filter(|found| {
                let length = found.path.as_os_str().len();
                length > 0 && length <= MAX_PATH
            });
            match found {
                Some(found) => {
                    let bytes = found.path.as_os_str().as_bytes();
                    output.write_all(&(bytes.len() as u32).to_le_bytes())?;
                    output.write_all(bytes)?;
                    output.write_all(&found.started.to_le_bytes())?;
                }
                None => output.write_all(&0u32.to_le_bytes())?,
            }
            output.flush()?;
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_lookup_answers_with_the_executable_or_nothing() {
            let mut requests = Vec::new();
            requests.extend_from_slice(&(std::process::id() as i32).to_le_bytes());
            requests.extend_from_slice(&i32::MAX.to_le_bytes());
            requests.extend_from_slice(&0i32.to_le_bytes());
            let mut answers = Vec::new();
            serve(requests.as_slice(), &mut answers).unwrap();

            let own = std::env::current_exe().unwrap();
            let own = own.as_os_str().as_bytes();
            let started = read(std::process::id() as i32).unwrap().started;
            assert_ne!(started, 0);
            let mut expected = (own.len() as u32).to_le_bytes().to_vec();
            expected.extend_from_slice(own);
            expected.extend_from_slice(&started.to_le_bytes());
            expected.extend_from_slice(&0u32.to_le_bytes());
            expected.extend_from_slice(&0u32.to_le_bytes());
            assert_eq!(answers, expected);
        }

        #[test]
        fn a_program_cannot_choose_its_start_time_by_its_name() {
            let fields = "S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 4242 20 21";
            assert_eq!(start_time(&format!("77 (cat) {fields}")), Some(4242));
            let name = "x) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 1 (";
            assert_eq!(start_time(&format!("77 ({name}) {fields}")), Some(4242));
            assert_eq!(start_time("77 (cat) S 1"), None);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn identify(_stream: &UnixStream) -> io::Result<PeerProcess> {
    Ok(PeerProcess::UNKNOWN)
}

/// The listening end of an endpoint.
pub(crate) struct Listener {
    listener: UnixListener,
    path: PathBuf,
}

impl Listener {
    pub(crate) fn bind(endpoint: &Endpoint) -> Result<Self, IpcError> {
        let path = socket_path(endpoint)?;
        if fs::symlink_metadata(&path).is_ok() {
            // A daemon that answers is running; a socket nobody answers on was
            // left behind by one that did not exit cleanly.
            if UnixStream::connect(&path).is_ok() {
                return Err(IpcError::AlreadyRunning);
            }
            fs::remove_file(&path)?;
        }
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        Ok(Self { listener, path })
    }

    /// Waits for the next client.
    pub(crate) fn accept(&self) -> io::Result<(Stream, PeerProcess)> {
        let (stream, _) = self.listener.accept()?;
        let process = identify(&stream)?;
        Ok((stream, process))
    }

    /// Makes a blocked `accept` return.
    pub(crate) fn wake(&self) {
        let _ = UnixStream::connect(&self.path);
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Connects to the daemon listening on `endpoint`.
pub(crate) fn connect(endpoint: &Endpoint) -> Result<(Stream, PeerProcess), IpcError> {
    let path = socket_path(endpoint)?;
    let stream = match UnixStream::connect(&path) {
        Ok(stream) => stream,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Err(IpcError::NotRunning);
        }
        Err(error) => return Err(error.into()),
    };
    let process = identify(&stream)?;
    Ok((stream, process))
}

/// Starts `command` as a process that outlives this one and is not reached by
/// the signals of this one's terminal.
pub(crate) fn spawn_detached(command: &mut std::process::Command) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
}

/// The executable of this process, in the form paths are compared in.
pub(crate) fn current_exe() -> io::Result<PathBuf> {
    std::env::current_exe()
}

/// Brings a path into the form paths are compared in: here, as it is.
pub(crate) fn comparable(path: &std::path::Path) -> PathBuf {
    path.to_path_buf()
}
