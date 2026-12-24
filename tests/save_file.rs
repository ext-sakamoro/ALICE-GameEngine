//! The kept file is the old one or the new one, whole, wherever the writing stops; one program at a
//! time has the folder; and nothing else in the folder is touched.

use alice_game_engine::save_file::{read, OpenError, SaveDir, Step};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NAME: &str = "game.txt";
const STEPS: [Step; 4] = [Step::Write, Step::SyncFile, Step::Rename, Step::SyncFolder];
/// The folder the helper test below works in; without it the helper does nothing.
const HELPER: &str = "SAVE_FILE_TEST_FOLDER";
const TURNS: usize = 50;

/// An empty folder of one test, removed at its end
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let path = std::env::temp_dir().join(format!("save-file-{}-{test}", std::process::id()));
        std::fs::create_dir(&path).expect("a new folder");
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn kept(folder: &Path) -> Option<Vec<u8>> {
    read(&folder.join(NAME), 1 << 20).expect("reads")
}

fn names(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).expect("a folder");
    let name = |e: io::Result<std::fs::DirEntry>| e.unwrap().file_name().into_string().unwrap();
    let mut names: Vec<String> = entries.map(name).collect();
    names.sort();
    names
}

/// A text whose length and every byte come from `turn`: a mix of two is neither
fn text(turn: usize) -> Vec<u8> {
    let byte = b'a' + (turn % 26) as u8;
    let mut text = format!("{turn}\n").into_bytes();
    text.resize(text.len() + 4096 + 512 * (turn % 7), byte);
    text
}

#[test]
fn a_replacement_stopped_at_any_step_leaves_the_old_or_the_new() {
    let mut stopped = 0;
    for old in [None, Some(text(1))] {
        for stop in STEPS {
            let folder = Folder::new(&format!("stop-{stop:?}-{}", old.is_some()));
            let saves = SaveDir::open(&folder.0).expect("opens");
            if let Some(old) = &old {
                saves.replace(NAME, old).expect("written");
            }
            let mut seen = Vec::new();
            let result = saves.replace_watched(NAME, &text(2), |step| {
                seen.push(step);
                if step == stop {
                    return Err(io::Error::other("stopped"));
                }
                Ok(())
            });
            assert_eq!(result.unwrap_err().to_string(), "stopped");
            let at = STEPS.iter().position(|s| *s == stop).unwrap();
            assert_eq!(seen, STEPS[..=at], "the steps before the stop");
            let want = if stop == Step::SyncFolder {
                Some(text(2))
            } else {
                old.clone()
            };
            assert_eq!(kept(&folder.0), want, "{stop:?}");
            // the next program finds the folder clean, and writes
            drop(saves);
            let saves = SaveDir::open(&folder.0).expect("opens again");
            let mut left = vec!["lock".to_string()];
            left.extend(want.map(|_| NAME.to_string()));
            left.sort();
            assert_eq!(names(&folder.0), left, "{stop:?}");
            saves.replace(NAME, &text(3)).expect("written");
            assert_eq!(kept(&folder.0), Some(text(3)));
            stopped += 1;
        }
    }
    assert_eq!(stopped, 8);
}

#[test]
fn the_steps_go_in_their_order_and_the_bytes_are_written_before_the_name() {
    let folder = Folder::new("order");
    let saves = SaveDir::open(&folder.0).expect("opens");
    let mut seen = Vec::new();
    saves
        .replace_watched(NAME, &text(5), |step| {
            let new = read(&folder.0.join("new.tmp"), 1 << 20)?;
            let expected = match step {
                Step::Write | Step::SyncFolder => None,
                Step::SyncFile | Step::Rename => Some(text(5)),
            };
            assert_eq!(new, expected, "{step:?}");
            seen.push(step);
            Ok(())
        })
        .expect("written");
    assert_eq!(seen, STEPS);
}

#[test]
fn a_second_one_waits_for_the_first_to_be_gone() {
    let folder = Folder::new("second");
    let first = SaveDir::open(&folder.0).expect("opens");
    assert_eq!(first.path(), folder.0);
    first.replace(NAME, &text(1)).expect("written");
    // what the first is writing is not the second's to remove
    std::fs::write(folder.0.join("new.tmp"), b"half").unwrap();
    assert!(matches!(SaveDir::open(&folder.0), Err(OpenError::InUse)));
    assert_eq!(names(&folder.0), [NAME, "lock", "new.tmp"]);
    // reading asks for no lock
    assert_eq!(kept(&folder.0), Some(text(1)));
    drop(first);
    SaveDir::open(&folder.0).expect("opens once the first is gone");
}

#[test]
fn a_folder_that_cannot_be_made_is_not_one_in_use() {
    let folder = Folder::new("no-folder");
    let file = folder.0.join("a-file");
    std::fs::write(&file, b"").unwrap();
    let error = SaveDir::open(&file.join("inside")).unwrap_err();
    assert!(matches!(error, OpenError::Io(_)), "{error}");
    // a folder that is not there yet is made, with those above it
    let deep = folder.0.join("a/b/c");
    SaveDir::open(&deep).expect("made");
    assert_eq!(names(&deep), ["lock"]);
}

#[test]
fn only_a_plain_name_is_written() {
    let folder = Folder::new("names");
    let saves = SaveDir::open(&folder.0.join("in")).expect("opens");
    let bad = [
        "", ".", "..", "../out", "a/b", "a/", "lock", "Lock", "new.tmp",
    ];
    for name in bad {
        let error = saves.replace(name, b"x").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{name:?}");
    }
    assert_eq!(names(&folder.0), ["in"]);
    assert_eq!(names(&folder.0.join("in")), ["lock"]);
}

#[test]
fn a_file_is_read_whole_or_not_at_all() {
    let folder = Folder::new("read");
    let path = folder.0.join(NAME);
    assert_eq!(read(&path, 10).unwrap(), None);
    std::fs::write(&path, [7; 10]).unwrap();
    assert_eq!(read(&path, 10).unwrap(), Some(vec![7; 10]));
    assert_eq!(read(&path, 9).unwrap_err().kind(), ErrorKind::FileTooLarge);
    assert_eq!(read(&path, usize::MAX).unwrap(), Some(vec![7; 10]));
    // what is there and is no file is an error, not an absence
    assert!(read(&folder.0, 10).is_err());
}

/// Not a test of its own: the program [`a_program_killed_while_writing_leaves_one_of_its_texts`]
/// starts and kills
#[test]
fn helper_that_writes_until_it_is_killed() {
    let Some(folder) = std::env::var_os(HELPER) else {
        return;
    };
    let saves = SaveDir::open(Path::new(&folder)).expect("the folder of the killed one is free");
    let start = std::time::Instant::now();
    for turn in 0.. {
        saves.replace(NAME, &text(turn)).expect("written");
        // a killer that is gone leaves no writer behind
        assert!(start.elapsed().as_secs() < 60, "nobody killed it");
    }
}

#[test]
fn a_program_killed_while_writing_leaves_one_of_its_texts() {
    let folder = Folder::new("killed");
    let (mut whole, mut half) = (0, 0);
    for turn in 0..TURNS {
        let _ = std::fs::remove_file(folder.0.join(NAME));
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "helper_that_writes_until_it_is_killed"])
            .env(HELPER, &folder.0)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("starts");
        // it is killed at another moment of its writing each time, once it has written
        while kept(&folder.0).is_none() {
            assert!(child.try_wait().unwrap().is_none(), "it ended by itself");
            std::thread::yield_now();
        }
        std::thread::sleep(std::time::Duration::from_micros(137 * turn as u64));
        child.kill().expect("killed");
        child.wait().expect("gone");
        half += usize::from(folder.0.join("new.tmp").exists());
        let found = kept(&folder.0).expect("a file");
        let end = found.iter().position(|b| *b == b'\n').expect("a line");
        let number = std::str::from_utf8(&found[..end]).unwrap().parse();
        assert!(found == text(number.expect("a number")), "neither text");
        whole += 1;
    }
    println!("{whole} killed, {half} of them with a new file begun");
    assert_eq!(whole, TURNS);
    assert!(half > 0, "never killed while it wrote");
}
