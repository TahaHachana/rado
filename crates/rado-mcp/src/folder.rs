//! The folder that agents may read and write bots in (AGT-7).

use std::ffi::OsStr;
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

#[derive(Debug)]
pub struct Folder {
    /// Without links or `..` in it.
    root: PathBuf,
}

impl Folder {
    pub fn new(path: &Path) -> Result<Self, String> {
        let shown = path.display();
        let root = path
            .canonicalize()
            .map_err(|e| format!("cannot use the folder {shown}: {e}"))?;
        match root.is_dir() {
            true => Ok(Self { root }),
            false => Err(format!("{shown} is not a folder")),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn read(&self, file: &str) -> Result<String, String> {
        let path = self.existing(file)?;
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {file}: {e}"))?;
        match rado_run::is_session(&text) {
            true => Err(format!("{file} has logins, which are not shown")),
            false => Ok(text),
        }
    }

    /// Writes a file. One that exists is only replaced if `replace`.
    pub fn write(&self, file: &str, text: &str, replace: bool) -> Result<(), String> {
        let path = self.path(file)?;
        // It must not be a link, even one that leads nowhere yet.
        if path.symlink_metadata().is_ok() {
            if !replace {
                return Err(format!("{file} exists; `replace` lets it be replaced"));
            }
            let path = self.existing(file)?;
            if matches!(rado_run::read_session(&path), Ok(Some(_))) {
                return Err(format!("{file} has logins, and is not replaced"));
            }
            return rado_run::replace_file(&path, text)
                .map_err(|e| format!("cannot write {file}: {e}"));
        }
        // Fails if somebody just made one.
        let created = std::fs::File::create_new(self.new_file(&path, file)?);
        created
            .and_then(|mut new| new.write_all(text.as_bytes()))
            .map_err(|e| format!("cannot write {file}: {e}"))
    }

    /// Where a file with logins is, or will be. One that exists must have some.
    pub fn session(&self, file: &str) -> Result<PathBuf, String> {
        let path = self.path(file)?;
        if path.symlink_metadata().is_err() {
            return self.new_file(&path, file);
        }
        let path = self.existing(file)?;
        match rado_run::read_session(&path) {
            Ok(_) => Ok(path),
            Err(_) => Err(format!("{file} is not a file that `session` saved")),
        }
    }

    /// Where the rows of the stages `store` are, or will be.
    pub fn store(&self, file: &str) -> Result<PathBuf, String> {
        let path = Path::new(file);
        if path.extension() != Some(OsStr::new("jsonl")) {
            return Err(format!("{file} is not a .jsonl file"));
        }
        if path.components().any(|part| part == Component::ParentDir) {
            return Err(self.outside(file));
        }
        let path = self.root.join(path);
        match path.symlink_metadata() {
            Ok(_) => self.given(file),
            Err(_) => self.new_file(&path, file),
        }
    }

    /// The folder that a file is in, or will be.
    pub fn of(&self, file: &str) -> Result<PathBuf, String> {
        let path = self.new_file(&self.path(file)?, file)?;
        Ok(path.parent().unwrap_or(&self.root).to_owned())
    }

    /// Where a file of any kind really is, for a bot to upload.
    pub fn given(&self, file: &str) -> Result<PathBuf, String> {
        let path = Path::new(file);
        if path.components().any(|part| part == Component::ParentDir) {
            return Err(self.outside(file));
        }
        let real = self.root.join(path).canonicalize();
        let real = real.map_err(
            |e| match path.is_absolute() && !path.starts_with(&self.root) {
                // Whether there is such a file elsewhere is not told.
                true => self.outside(file),
                false => format!("cannot read {file}: {e}"),
            },
        )?;
        self.check(&real, file)?;
        match real.is_file() {
            true => Ok(real),
            false => Err(format!("{file} is not a file")),
        }
    }

    /// Where a file that does not exist really will be.
    fn new_file(&self, path: &Path, file: &str) -> Result<PathBuf, String> {
        let folder = path.parent().unwrap_or(&self.root);
        let folder = folder.canonicalize().map_err(|e| match e.kind() {
            ErrorKind::NotFound => format!("the folder of {file} does not exist"),
            _ => format!("cannot write {file}: {e}"),
        })?;
        self.check(&folder, file)?;
        Ok(folder.join(path.file_name().unwrap_or_default()))
    }

    /// Where a file that exists really is.
    pub fn existing(&self, file: &str) -> Result<PathBuf, String> {
        let path = self.path(file)?;
        let real = path
            .canonicalize()
            .map_err(|e| format!("cannot read {file}: {e}"))?;
        self.check(&real, file)?;
        // A link could give it another name.
        is_json(&real, file)?;
        Ok(real)
    }

    fn path(&self, file: &str) -> Result<PathBuf, String> {
        let path = Path::new(file);
        is_json(path, file)?;
        if path.components().any(|part| part == Component::ParentDir) {
            return Err(self.outside(file));
        }
        Ok(self.root.join(path))
    }

    fn check(&self, path: &Path, file: &str) -> Result<(), String> {
        match path.starts_with(&self.root) {
            true => Ok(()),
            false => Err(self.outside(file)),
        }
    }

    fn outside(&self, file: &str) -> String {
        let root = self.root.display();
        format!("{file} is not in {root}, the only folder that this server uses")
    }
}

fn is_json(path: &Path, file: &str) -> Result<(), String> {
    match path.extension() == Some(OsStr::new("json")) {
        true => Ok(()),
        false => Err(format!("{file} is not a .json file")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agt_7_files_stay_in_one_folder() {
        let base = std::env::temp_dir().join(format!("rado-mcp-folder-{}", std::process::id()));
        let inside = base.join("in");
        std::fs::create_dir_all(inside.join("sub")).unwrap();
        std::fs::write(base.join("out.json"), "secret").unwrap();
        std::fs::write(inside.join("a.txt"), "text").unwrap();
        let folder = Folder::new(&inside).unwrap();

        folder.write("sub/a.json", "1", false).unwrap();
        assert_eq!(folder.read("sub/a.json").unwrap(), "1");
        let whole = inside.join("sub/a.json");
        assert_eq!(folder.read(whole.to_str().unwrap()).unwrap(), "1");
        assert!(
            folder
                .write("sub/a.json", "2", false)
                .unwrap_err()
                .contains("exists")
        );
        folder.write("sub/a.json", "2", true).unwrap();
        assert_eq!(folder.read("sub/a.json").unwrap(), "2");

        let login = r#"{ "cookies": [], "origins": [] }"#;
        let store = folder.root().join("sub/seen.jsonl");
        assert_eq!(folder.store("sub/seen.jsonl").unwrap(), store);
        std::fs::write(&store, "").unwrap();
        assert_eq!(folder.store("sub/seen.jsonl").unwrap(), store);
        let sibling = base.join("in2.jsonl");
        for file in [
            "../seen.jsonl",
            sibling.to_str().unwrap(),
            "none/seen.jsonl",
            "sub/a.json",
        ] {
            assert!(folder.store(file).is_err(), "{file}");
        }
        assert_eq!(
            folder.of("sub/new.json").unwrap(),
            folder.root().join("sub")
        );
        assert_eq!(folder.of("new.json").unwrap(), folder.root());
        assert!(folder.of("../new.json").is_err());

        let session = folder.session("sub/login.json").unwrap();
        assert_eq!(session, folder.root().join("sub/login.json"));
        std::fs::write(&session, login).unwrap();
        assert_eq!(folder.session("sub/login.json").unwrap(), session);
        assert!(
            folder
                .read("sub/login.json")
                .unwrap_err()
                .contains("logins")
        );
        assert!(folder.write("sub/login.json", "1", true).is_err());
        for file in ["sub/a.json", "../new.json", "new.txt", "none/new.json"] {
            assert!(folder.session(file).is_err(), "{file}");
        }

        let text = folder.root().join("a.txt");
        assert_eq!(folder.given("a.txt").unwrap(), text);
        assert_eq!(folder.given(text.to_str().unwrap()).unwrap(), text);

        let out = base.join("out.json");
        for file in [
            "../out.json",
            out.to_str().unwrap(),
            "/no/file",
            "sub",
            "no.txt",
            "",
        ] {
            assert!(folder.given(file).is_err(), "{file}");
        }
        let new = base.join("new.json");
        for file in [
            "../out.json",
            "sub/../../out.json",
            out.to_str().unwrap(),
            "a.txt",
            "",
            "no.json",
        ] {
            assert!(folder.read(file).is_err(), "{file}");
        }
        for file in [
            "../new.json",
            new.to_str().unwrap(),
            "a.txt",
            "none/new.json",
        ] {
            assert!(folder.write(file, "x", true).is_err(), "{file}");
        }
        assert!(!new.exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            symlink(&out, inside.join("link.json")).unwrap();
            symlink(&new, inside.join("nowhere.json")).unwrap();
            symlink(&base, inside.join("up")).unwrap();
            symlink(inside.join("a.txt"), inside.join("text.json")).unwrap();
            for file in ["link.json", "nowhere.json", "up/out.json", "text.json"] {
                assert!(folder.read(file).is_err(), "{file}");
                assert!(folder.write(file, "x", true).is_err(), "{file}");
                assert!(folder.write(file, "x", false).is_err(), "{file}");
                assert!(folder.session(file).is_err(), "{file}");
            }
            for file in ["link.json", "nowhere.json", "up/out.json"] {
                assert!(folder.given(file).is_err(), "{file}");
            }
            assert!(folder.write("up/new.json", "x", true).is_err());
            assert!(folder.of("up/new.json").is_err());
            symlink(base.join("out.jsonl"), inside.join("link.jsonl")).unwrap();
            assert!(folder.store("link.jsonl").is_err());
            assert!(folder.store("up/new.jsonl").is_err());
            assert!(!new.exists());
        }
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "secret");
        assert!(Folder::new(&out).is_err());
        std::fs::remove_dir_all(&base).unwrap();
    }
}
