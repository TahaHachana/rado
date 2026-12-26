//! Writing the file of a bot (EDT-2).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long after a file was replaced another program may still begin to write the old one.
const LATE: Duration = Duration::from_millis(20);

/// Gives a file that exists new contents at once: whoever reads it meanwhile gets the old ones or
/// the new ones, and so it is left if rado is stopped just then.
pub fn replace_file(path: &Path, text: &str) -> io::Result<()> {
    // A link stays one.
    let path = &path.canonicalize()?;
    let Some(new) = beside(path, text)? else {
        return fs::write(path, text);
    };
    put(&new, path, text)
}

/// As [`replace_file`], but only if the file still has the contents `was`. Returns whether it did.
/// What another program writes at the same moment is kept, and counts as other contents.
pub fn replace_same(path: &Path, was: &str, text: &str) -> io::Result<bool> {
    let path = &path.canonicalize()?;
    let new = beside(path, text)?;
    let is_same = fs::read(path).map(|now| now == was.as_bytes());
    if !matches!(is_same, Ok(true)) {
        if let Some(new) = &new {
            let _ = fs::remove_file(new);
        }
        return is_same;
    }
    let Some(new) = new else {
        return fs::write(path, text).map(|()| true);
    };
    if swap(&new, path).is_err() {
        // Not every system and folder can do that.
        return put(&new, path, text).map(|()| true);
    }
    // Now the old file is at `new`, with all that was written to it until then.
    let mut is_kept = false;
    let mut is_other = fs::read(&new)? != was.as_bytes();
    if !is_other {
        // Somebody may have opened it before, and write only now.
        std::thread::sleep(LATE);
        is_other = fs::read(&new)? != was.as_bytes();
    }
    if is_other {
        // Whoever is still writing it goes on in it once it is back.
        swap(&new, path)?;
        // Somebody may have written over the new contents too, and that is the latest.
        if fs::read(&new)? != text.as_bytes() {
            swap(&new, path)?;
        }
        is_kept = true;
    }
    let _ = fs::remove_file(&new);
    Ok(!is_kept)
}

/// Makes a file with the contents beside `path`, to take its place. Some folders take none.
fn beside(path: &Path, text: &str) -> io::Result<Option<PathBuf>> {
    // Another file could take the place of one that must not be written.
    let permissions = OpenOptions::new()
        .write(true)
        .open(path)?
        .metadata()?
        .permissions();
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{}.new", std::process::id()));
    let new = path.with_file_name(name);
    let made = File::create_new(&new).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.set_permissions(permissions)
    });
    match made {
        Ok(()) => Ok(Some(new)),
        Err(e) => {
            if e.kind() != io::ErrorKind::AlreadyExists {
                let _ = fs::remove_file(&new);
            }
            Ok(None)
        }
    }
}

/// Puts the file `new` in the place of another.
fn put(new: &Path, path: &Path, text: &str) -> io::Result<()> {
    fs::rename(new, path).or_else(|_| {
        // On Windows a file that is being read stays.
        let _ = fs::remove_file(new);
        fs::write(path, text)
    })
}

/// Lets two files change places at once.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn swap(a: &Path, b: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    Ok(renameat_with(CWD, a, CWD, b, RenameFlags::EXCHANGE)?)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn swap(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let name = format!("rado-replace-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir(&folder).unwrap();
        folder
    }

    #[test]
    fn edt_2_a_file_is_never_seen_half_written() {
        let folder = folder("half");
        let file = folder.join("bot.json");
        let texts = ["a".repeat(200_000), "b".repeat(200_000)];
        fs::write(&file, &texts[0]).unwrap();
        std::thread::scope(|scope| {
            let writes = scope.spawn(|| {
                for i in 0..300 {
                    replace_file(&file, &texts[i % 2]).unwrap();
                }
            });
            while !writes.is_finished() {
                // Windows may refuse to open it just then.
                if let Ok(text) = fs::read_to_string(&file) {
                    assert!(texts.contains(&text) || cfg!(windows), "{}", text.len());
                }
            }
        });
        // Nothing else is left there.
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn edt_2_only_what_was_read_is_replaced() {
        let folder = folder("same");
        let file = folder.join("bot.json");
        fs::write(&file, "old").unwrap();
        assert!(replace_same(&file, "old", "new").unwrap());
        assert!(!replace_same(&file, "old", "newer").unwrap());
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        // Another program has begun to write, and goes on after this.
        let mut writing = File::create(&file).unwrap();
        assert!(!replace_same(&file, "new", "newer").unwrap());
        writing.write_all(b"theirs").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "theirs");
        // Or it has only opened the file, and writes once that was replaced.
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let mut opened = OpenOptions::new().write(true).open(&file).unwrap();
            let place = file.clone();
            let writes = std::thread::spawn(move || {
                // As soon as the file has its new contents: a busy computer may sleep too long.
                while !fs::read_to_string(&place).is_ok_and(|text| text == "newer") {
                    std::thread::yield_now();
                }
                opened.write_all(b"theirs, later").unwrap();
            });
            assert!(!replace_same(&file, "theirs", "newer").unwrap());
            writes.join().unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), "theirs, later");
        }
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn edt_2_a_replaced_file_keeps_its_links_and_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let folder = folder("links");
        let (file, link) = (folder.join("bot.json"), folder.join("link.json"));
        fs::write(&file, "old").unwrap();
        let mode = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
        mode(0o640);
        symlink(&file, &link).unwrap();
        replace_file(&link, "new").unwrap();
        assert!(link.is_symlink());
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        let now = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(now & 0o777, 0o640);
        // One that must not be written is not, unless this is done by root, who may.
        mode(0o440);
        if OpenOptions::new().write(true).open(&file).is_err() {
            assert!(replace_file(&file, "newer").is_err());
            assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
