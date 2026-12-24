//! Files a program keeps between its runs: where they go, one writer at a time, and a replacement
//! that leaves the old file or the new one, whole.
//!
//! [`SaveDir::open`] makes the folder and takes its lock; a second program that opens the same
//! folder gets [`OpenError::InUse`]. The system gives the lock back when the program ends, however
//! it ends, so a file left behind never keeps the folder shut.
//!
//! [`SaveDir::replace`] writes the new bytes to a temporary file of the same folder, waits until
//! they are on the disk, gives that file the name of the old one, and waits for the folder. A
//! program that stops anywhere on the way leaves the bytes of before or the new ones.
//!
//! What this does not do: it does not tell whether the bytes read are the bytes written (keep a
//! checksum in the file), and it does not see a folder that another program changes without the lock.
//!
//! ```
//! use alice_game_engine::save_file::{read, OpenError, SaveDir};
//!
//! let folder = std::env::temp_dir().join(format!("save-file-doc-{}", std::process::id()));
//! let saves = SaveDir::open(&folder).expect("a folder of its own");
//! saves.replace("game.txt", b"floor 3\n").expect("written");
//! assert_eq!(read(&folder.join("game.txt"), 1024).unwrap().unwrap(), b"floor 3\n");
//! assert!(matches!(SaveDir::open(&folder), Err(OpenError::InUse)));
//! drop(saves);
//! std::fs::remove_dir_all(&folder).unwrap();
//! ```

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

/// The file whose lock says that the folder is in use. It stays, empty, when nobody has it.
const LOCK: &str = "lock";
/// The file new bytes are written to before they get their name.
const TEMPORARY: &str = "new.tmp";

/// The folder for what `app` keeps, as the system has it for programs: on macOS
/// `~/Library/Application Support/<app>`, on Windows `%APPDATA%\<app>`, on Linux
/// `$XDG_DATA_HOME/<app>` or `~/.local/share/<app>`. Nothing is made.
///
/// `None` when the system does not say (a variable is missing, empty or not an absolute path),
/// on other systems, and when `app` is not a plain name.
#[must_use]
pub fn data_dir(app: &str) -> Option<PathBuf> {
    folder(std::env::consts::OS, app, |name| std::env::var_os(name))
}

fn folder(os: &str, app: &str, var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let path = |name| var(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let parent = match os {
        "macos" => path("HOME")?.join("Library/Application Support"),
        "windows" => path("APPDATA")?,
        "linux" => match path("XDG_DATA_HOME") {
            Some(data) => data,
            None => path("HOME")?.join(".local/share"),
        },
        _ => return None,
    };
    is_plain(app).then(|| parent.join(app))
}

/// Whether `name` names something in a folder, and nothing outside it
fn is_plain(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(only)) if only == name) && parts.next().is_none()
}

/// The bytes of the file at `path`; `None` when there is none. It asks for no lock.
///
/// # Errors
/// When the file cannot be read, and [`io::ErrorKind::FileTooLarge`] when it has more than `most`
/// bytes (at most one byte more than that is read).
pub fn read(path: &Path, most: usize) -> io::Result<Option<Vec<u8>>> {
    let file = match File::open(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        opened => opened?,
    };
    let mut bytes = Vec::new();
    file.take((most as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > most {
        let why = format!("more than {most} bytes");
        return Err(io::Error::new(io::ErrorKind::FileTooLarge, why));
    }
    Ok(Some(bytes))
}

/// Why a folder was not opened
#[derive(Debug)]
pub enum OpenError {
    /// Another [`SaveDir`] has the folder, in this program or in another.
    InUse,
    /// The folder or its lock cannot be made.
    Io(io::Error),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InUse => write!(f, "the folder is in use"),
            Self::Io(e) => write!(f, "the folder cannot be used: {e}"),
        }
    }
}

impl std::error::Error for OpenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InUse => None,
            Self::Io(e) => Some(e),
        }
    }
}

impl From<io::Error> for OpenError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// The steps of [`SaveDir::replace`], in their order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The new bytes go to the temporary file.
    Write,
    /// The temporary file goes to the disk.
    SyncFile,
    /// The temporary file gets the name.
    Rename,
    /// The folder goes to the disk (nothing to do on Windows).
    SyncFolder,
}

/// A folder this program alone writes to, for as long as the value lives
#[derive(Debug)]
pub struct SaveDir {
    path: PathBuf,
    lock: File,
}

impl Drop for SaveDir {
    /// Closing the file is not enough: where a new process begins as a copy of this one, it has the
    /// open file too until its own program starts, and the lock would last as long.
    fn drop(&mut self) {
        // nobody is left to tell, and the end of the program gives it back
        let _ = self.lock.unlock();
    }
}

impl SaveDir {
    /// Makes the folder at `path` when there is none, takes its lock, and removes the temporary file
    /// a program that was stopped left there.
    ///
    /// # Errors
    /// [`OpenError::InUse`] when the folder is taken; nothing in it was changed then.
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        fs::create_dir_all(path)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.join(LOCK))?;
        lock.try_lock().map_err(|e| match e {
            TryLockError::WouldBlock => OpenError::InUse,
            TryLockError::Error(e) => OpenError::Io(e),
        })?;
        match fs::remove_file(path.join(TEMPORARY)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        Ok(Self {
            path: path.to_path_buf(),
            lock,
        })
    }

    /// The folder
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Makes `bytes` the content of the file `name` of the folder, whether or not there is one.
    ///
    /// # Errors
    /// When a step fails: the file has its old bytes, or, when only the last step failed, the new
    /// ones. [`io::ErrorKind::InvalidInput`] when `name` is not a plain name or is one of the two
    /// this folder uses itself (`lock`, `new.tmp`).
    pub fn replace(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.replace_watched(name, bytes, |_| Ok(()))
    }

    /// [`SaveDir::replace`], asking `before` ahead of every step. An error of `before` ends it there
    /// and leaves the folder as a program that was stopped would: a test sees each of those.
    ///
    /// # Errors
    /// Those of [`SaveDir::replace`], and the error of `before`.
    pub fn replace_watched(
        &self,
        name: &str,
        bytes: &[u8],
        mut before: impl FnMut(Step) -> io::Result<()>,
    ) -> io::Result<()> {
        // a system may take LOCK and lock for the same name
        let own = [LOCK, TEMPORARY]
            .iter()
            .any(|own| name.eq_ignore_ascii_case(own));
        if own || !is_plain(name) {
            let why = format!("{name:?} cannot be the name of a kept file");
            return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
        }
        let temporary = self.path.join(TEMPORARY);
        before(Step::Write)?;
        let mut file = File::create(&temporary)?;
        file.write_all(bytes)?;
        before(Step::SyncFile)?;
        file.sync_all()?;
        drop(file);
        before(Step::Rename)?;
        fs::rename(&temporary, self.path.join(name))?;
        before(Step::SyncFolder)?;
        // Windows opens no folder as a file
        #[cfg(unix)]
        File::open(&self.path)?.sync_all()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second handle of the lock's file, as a process that is just being started has one.
    #[test]
    fn save_file_lock_goes_with_the_value_and_not_with_its_last_handle() {
        let name = format!("save-file-{}-handle", std::process::id());
        let path = std::env::temp_dir().join(name);
        let saves = SaveDir::open(&path).expect("opens");
        let handle = saves.lock.try_clone().expect("a second handle");
        assert!(matches!(SaveDir::open(&path), Err(OpenError::InUse)));
        drop(saves);
        let again = SaveDir::open(&path).map(drop);
        drop(handle);
        fs::remove_dir_all(&path).expect("removed");
        again.expect("opens while the second handle is open");
    }

    #[cfg(unix)]
    #[test]
    fn save_file_folder_is_the_one_of_the_system() {
        let vars = |set: &'static [(&str, &str)]| {
            move |name: &str| {
                let found = set.iter().find(|(n, _)| *n == name);
                found.map(|(_, value)| OsString::from(value))
            }
        };
        let home: &[(&str, &str)] = &[("HOME", "/h")];
        let both: &[(&str, &str)] = &[("HOME", "/h"), ("XDG_DATA_HOME", "/d")];
        let relative: &[(&str, &str)] = &[("HOME", "/h"), ("XDG_DATA_HOME", "d")];
        let empty: &[(&str, &str)] = &[("HOME", ""), ("APPDATA", ""), ("XDG_DATA_HOME", "")];
        let roaming: &[(&str, &str)] = &[("HOME", "/h"), ("APPDATA", "/r")];
        for (os, set, want) in [
            ("macos", home, Some("/h/Library/Application Support/a.b")),
            ("macos", both, Some("/h/Library/Application Support/a.b")),
            ("windows", roaming, Some("/r/a.b")),
            ("windows", home, None),
            ("linux", home, Some("/h/.local/share/a.b")),
            ("linux", both, Some("/d/a.b")),
            ("linux", relative, Some("/h/.local/share/a.b")),
            ("macos", empty, None),
            ("windows", empty, None),
            ("linux", empty, None),
            ("android", both, None),
        ] {
            assert_eq!(
                folder(os, "a.b", vars(set)),
                want.map(PathBuf::from),
                "{os} {set:?}"
            );
        }
        for app in ["", ".", "..", "a/b", "/a", "a/", "../a"] {
            assert_eq!(folder("linux", app, vars(home)), None, "{app:?}");
        }
    }
}
