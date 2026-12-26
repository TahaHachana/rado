//! Files that a bot saves (RUN-8).

use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::error::{Code, Error};

/// Where files go unless the person says otherwise, from the folder rado runs in.
pub const FILES: &str = "files";

/// The longest name, in bytes, that all systems take with room for a number.
const LONGEST: usize = 200;

/// The files of one run, in a folder of their own.
#[derive(Debug, Clone)]
pub(crate) struct Files {
    folder: PathBuf,
    run: String,
    /// The paths of those that were saved, from the folder of all runs. Clones share them.
    saved: Arc<Mutex<HashSet<String>>>,
}

/// A file on its way. It goes away again unless it is [kept](NewFile::keep).
#[derive(Debug)]
pub(crate) struct NewFile {
    files: Files,
    part: PathBuf,
    is_kept: bool,
}

impl Files {
    pub fn new(folder: Option<&Path>, run: &str) -> Self {
        Self {
            folder: folder.unwrap_or(Path::new(FILES)).to_owned(),
            run: run.to_owned(),
            saved: Arc::default(),
        }
    }

    /// The folder of the run's files.
    fn own(&self) -> PathBuf {
        self.folder.join(&self.run)
    }

    /// Where a file is, by its path from the folder of all runs.
    pub fn at(&self, path: &str) -> PathBuf {
        self.folder.join(path)
    }

    /// Where a file is that this run saved, by its path from the folder of all runs.
    pub fn saved(&self, path: &str) -> Option<PathBuf> {
        let is_own = self.saved.lock().unwrap().contains(path);
        is_own.then(|| self.at(path))
    }

    /// Starts a file with the contents of another.
    pub async fn copy(&self, from: PathBuf) -> Result<NewFile, Error> {
        self.begin(move |file| io::copy(&mut File::open(from)?, file).map(|_| ()))
            .await
    }

    /// Starts a file with these contents.
    pub async fn write(&self, bytes: Vec<u8>) -> Result<NewFile, Error> {
        self.begin(move |file| io::Write::write_all(file, &bytes))
            .await
    }

    async fn begin(
        &self,
        write: impl FnOnce(&mut File) -> io::Result<()> + Send + 'static,
    ) -> Result<NewFile, Error> {
        let files = self.clone();
        // It can take a while.
        let written = tokio::task::spawn_blocking(move || files.start(write));
        written.await.unwrap_or_else(|e| {
            let message = format!("cannot save a file: {e}");
            Err(Error::new(Code::DownloadFailed, message))
        })
    }

    fn start(&self, write: impl FnOnce(&mut File) -> io::Result<()>) -> Result<NewFile, Error> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let failed = |e| failed(&self.own(), &e);
        fs::create_dir_all(self.own()).map_err(failed)?;
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let part = self.own().join(format!(".{number}.part"));
        let mut file = File::create_new(&part).map_err(failed)?;
        let new = NewFile {
            files: self.clone(),
            part,
            is_kept: false,
        };
        write(&mut file).map_err(failed)?;
        Ok(new)
    }
}

fn failed(path: &Path, error: &io::Error) -> Error {
    let message = format!("cannot save a file in {}: {error}", path.display());
    Error::new(Code::DownloadFailed, message)
}

impl NewFile {
    /// Gives the file its name, or that with a number if there is one already. Returns its path from
    /// the folder of all runs, and its size.
    pub fn keep(mut self, name: &str) -> Result<(String, u64), Error> {
        let own = self.files.own();
        let (stem, end) = split(name);
        let mut number = 1;
        loop {
            let name = match number {
                1 => name.to_owned(),
                n => format!("{stem}-{n}{end}"),
            };
            let path = own.join(&name);
            // This takes the name, so that no other file is replaced.
            match File::create_new(&path) {
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    number += 1;
                    continue;
                }
                Err(e) => return Err(failed(&path, &e)),
            }
            if let Err(e) = fs::rename(&self.part, &path) {
                let _ = fs::remove_file(&path);
                return Err(failed(&path, &e));
            }
            self.is_kept = true;
            let size = fs::metadata(&path).map(|about| about.len());
            let path = format!("{}/{name}", self.files.run);
            self.files.saved.lock().unwrap().insert(path.clone());
            return Ok((path, size.unwrap_or_default()));
        }
    }
}

impl Drop for NewFile {
    fn drop(&mut self) {
        if !self.is_kept {
            let _ = fs::remove_file(&self.part);
            // Only an empty folder goes.
            let _ = fs::remove_dir(self.files.own());
        }
    }
}

/// A name and its ending, such as `.jpg`.
fn split(name: &str) -> (&str, &str) {
    let dot = name
        .rfind('.')
        .filter(|&dot| dot > 0 && (2..=12).contains(&(name.len() - dot)));
    name.split_at(dot.unwrap_or(name.len()))
}

/// A name for a file: `wanted`, with the ending of `given` if it has none, or else `given`. It is a
/// plain name on every system, and never one of a hidden file.
pub(crate) fn name(wanted: Option<&str>, given: &str) -> String {
    let given = plain(given);
    let Some(wanted) = wanted else {
        return given;
    };
    let wanted = plain(wanted);
    match split(&wanted) {
        (_, "") => format!("{wanted}{}", split(&given).1),
        _ => wanted,
    }
}

/// A name for a file that rado made, which has this ending whatever else the name says.
pub(crate) fn named(wanted: &str, ending: &str) -> String {
    let wanted = plain(wanted);
    match wanted.to_lowercase().ends_with(ending) {
        true => wanted,
        false => plain(&format!("{wanted}{ending}")),
    }
}

fn plain(name: &str) -> String {
    let safe = |c: char| match c {
        '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
        // Marks that change the direction of text can hide how a name ends.
        '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '_',
        c if c.is_control() => '_',
        c => c,
    };
    let name: String = name.trim().chars().map(safe).collect();
    let name = name.trim_end_matches(['.', ' ']);
    let (stem, end) = split(name);
    let room = LONGEST - end.len();
    let cut = (0..=stem.len().min(room)).rev();
    let cut = cut.into_iter().find(|&at| stem.is_char_boundary(at));
    let stem = &stem[..cut.unwrap_or_default()];
    // Names of devices on Windows, whatever the ending.
    let first = stem.split('.').next().unwrap_or_default().trim_end();
    let first = first.to_ascii_uppercase();
    let is_device = matches!(&*first, "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|port| {
            let rest = first.strip_prefix(port);
            rest.is_some_and(|rest| rest.chars().count() == 1 && !rest.starts_with('0'))
        });
    match stem {
        "" => format!("file{end}"),
        _ if is_device || stem.starts_with('.') => format!("_{stem}{end}"),
        _ => format!("{stem}{end}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_8_names_are_plain_on_every_system() {
        let names = [
            ("photo.jpg", "photo.jpg"),
            ("../../.bashrc", "_.._.._.bashrc"),
            ("/etc/passwd", "_etc_passwd"),
            ("C:\\boot.ini", "C__boot.ini"),
            (".bashrc", "_.bashrc"),
            ("..", "file"),
            ("", "file"),
            ("a\n\u{202e}gpj.exe", "a__gpj.exe"),
            ("nul.txt", "_nul.txt"),
            ("COM1", "_COM1"),
            ("common.txt", "common.txt"),
            ("dots. . ", "dots"),
            ("été 1/2.pdf", "été 1_2.pdf"),
        ];
        for (given, expected) in names {
            assert_eq!(name(None, given), expected, "{given:?}");
            assert_eq!(name(Some(given), "x"), expected, "{given:?}");
        }
        let long = name(None, &format!("{}.jpeg", "é".repeat(300)));
        assert!(long.len() <= LONGEST && long.ends_with("é.jpeg"), "{long}");
        // The ending of the file goes with a name that has none.
        assert_eq!(name(Some("Lamp"), "a.jpg"), "Lamp.jpg");
        assert_eq!(name(Some("Lamp.png"), "a.jpg"), "Lamp.png");
        assert_eq!(name(Some("Lamp"), "a"), "Lamp");
        assert_eq!(named("a/b", ".png"), "a_b.png");
        assert_eq!(named("v1.2", ".png"), "v1.2.png");
        assert_eq!(named("A.PNG", ".png"), "A.PNG");
        let long = named(&"a".repeat(300), ".png");
        assert!(long.len() <= LONGEST && long.ends_with("a.png"), "{long}");
    }

    #[test]
    fn run_8_no_file_is_replaced_or_left_half() {
        let folder = std::env::temp_dir().join(format!("rado-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let files = Files::new(Some(&folder), "one");
        let start = |text: &str| {
            let text = text.to_owned();
            files.start(move |file| io::Write::write_all(file, text.as_bytes()))
        };
        drop(start("half").unwrap());
        assert!(!folder.join("one").exists());
        let kept = |text| start(text).unwrap().keep("a.txt").unwrap();
        assert_eq!(kept("first"), ("one/a.txt".into(), 5));
        assert_eq!(kept("second"), ("one/a-2.txt".into(), 6));
        assert_eq!(kept("third"), ("one/a-3.txt".into(), 5));
        // STP-13: only what was saved counts, whatever else is there.
        fs::write(folder.join("one/other.txt"), "").unwrap();
        assert_eq!(files.saved("one/a.txt"), Some(folder.join("one/a.txt")));
        for path in ["one/other.txt", "one/../one/a.txt", "a.txt", ""] {
            assert_eq!(files.saved(path), None, "{path}");
        }
        fs::remove_file(folder.join("one/other.txt")).unwrap();
        drop(start("half").unwrap());
        let read = |name| fs::read_to_string(folder.join("one").join(name)).unwrap();
        assert_eq!(
            (read("a.txt"), read("a-2.txt")),
            ("first".into(), "second".into())
        );
        assert_eq!(fs::read_dir(folder.join("one")).unwrap().count(), 3);
        fs::remove_dir_all(&folder).unwrap();
    }
}
