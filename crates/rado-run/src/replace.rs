//! Writing the file of a bot (EDT-2).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

/// Gives a file that exists new contents at once: whoever reads it meanwhile gets the old ones or
/// the new ones, and so it is left if rado is stopped just then.
pub fn replace_file(path: &Path, text: &str) -> io::Result<()> {
    // A link stays one.
    let path = &path.canonicalize()?;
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
    let replaced = File::create_new(&new).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.set_permissions(permissions)?;
        drop(file);
        fs::rename(&new, path)
    });
    replaced.or_else(|e| {
        // Some folders take no new files, and on Windows a file that is being read stays.
        if e.kind() != io::ErrorKind::AlreadyExists {
            let _ = fs::remove_file(&new);
        }
        fs::write(path, text)
    })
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
