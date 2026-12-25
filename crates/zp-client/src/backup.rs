//! Backup files on disk (`docs/spec/backup.md` §4). The vault daemon seals
//! them and has no access to the places they go to: the client writes them.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

/// What an unfinished file is called: the name it will have, and this.
const UNFINISHED: &str = ".part";

/// Writes a backup to `path`, replacing a file of that name. The file has its
/// name only once it is complete and on the disk, so that a backup cut short
/// (a full disk, a drive pulled out) neither looks like one nor takes the
/// place of the last.
pub fn write_file(path: &Path, data: &[u8]) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file name"))?;
    let mut unfinished = name.to_owned();
    unfinished.push(UNFINISHED);
    let unfinished = path.with_file_name(unfinished);
    let written = File::create(&unfinished).and_then(|mut file| {
        file.write_all(data)?;
        file.sync_all()
    });
    let done = written.and_then(|()| fs::rename(&unfinished, path));
    if done.is_err() {
        let _ = fs::remove_file(&unfinished);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_replaces_the_last_only_when_complete() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mine.zpbackup");
        write_file(&path, b"first").unwrap();
        write_file(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

        assert!(write_file(&dir.path().join("missing").join("a"), b"x").is_err());
        // The unfinished file cannot be made: the last backup stays.
        fs::create_dir(dir.path().join("mine.zpbackup.part")).unwrap();
        assert!(write_file(&path, b"third").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"second");
    }
}
