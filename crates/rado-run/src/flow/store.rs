//! The stage `store`, and the file that keeps its rows from one run to the next (FLW-13).

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use indexmap::IndexMap;
use rado_bot::stage::{Change, Store};
use serde_json::{Map, Value, json};

use super::order::key;
use super::work::Row;
use crate::error::{Code, Error};
use crate::replace::replace_file;
use crate::run::Result;
use crate::secret::Secrets;

/// The first line of every store, by which rado knows that it may replace the file.
const HEAD: &str = r#"{"rado":"store","version":1}"#;

/// Says that a row, with all that became of it, is through the flow. Until then it does not count
/// as kept, or a run that fails later would hide it from the next one.
#[derive(Debug)]
struct Ticket {
    is_through: Arc<AtomicBool>,
    is_lost: AtomicBool,
}

/// The tickets of a row, one from each `store` that it came through.
#[derive(Debug, Clone, Default)]
pub struct Tickets(Vec<Arc<Ticket>>);

impl Tickets {
    /// This row is dealt with. Others may have been made of it, and then the last one counts.
    pub fn done(self) {
        for ticket in self.0.into_iter().filter_map(Arc::into_inner) {
            let is_lost = ticket.is_lost.into_inner();
            ticket.is_through.store(!is_lost, Ordering::Relaxed);
        }
    }

    /// An error ended the flow at this row.
    pub fn lose(self) {
        for ticket in self.0 {
            ticket.is_lost.store(true, Ordering::Relaxed);
        }
    }

    /// Adds those of a row that is put together with this one.
    pub fn add(&mut self, other: Self) {
        self.0.extend(other.0);
    }
}

/// A row in the file.
#[derive(Debug)]
struct Kept {
    /// When it came last.
    seen: String,
    row: Map<String, Value>,
}

/// What a stage has.
#[derive(Debug, Default)]
struct Rows {
    /// Those of the file, and where the last one with a key is.
    old: Vec<Kept>,
    places: HashMap<String, usize>,
    /// Those of this run with their keys, and whether they are through.
    came: Vec<(String, Map<String, Value>, Arc<AtomicBool>)>,
    latest: HashMap<String, usize>,
}

/// The file of `--store`, which no other run has as long as this one does.
#[derive(Debug)]
pub struct StoreFile {
    path: PathBuf,
    secrets: Secrets,
    time: String,
    /// By the id of the stage. Those that the flow does not have any more stay.
    stages: Mutex<IndexMap<String, Rows>>,
    /// `None` if the file is only compared with.
    lock: Option<Lock>,
}

impl StoreFile {
    /// Reads the file, or makes it. One that is something else is an error, and stays as it is.
    pub fn open(path: &Path, secrets: Secrets, time: String) -> std::result::Result<Self, String> {
        let shown = path.display();
        let failed = |e: std::io::Error| format!("cannot use the store {shown}: {e}");
        match File::create_new(path) {
            Ok(mut file) => writeln!(file, "{HEAD}").map_err(failed)?,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            // Such as a folder that is not there.
            Err(e) if !path.exists() => return Err(failed(e)),
            Err(_) => {}
        }
        let given = path;
        let path = path.canonicalize().map_err(failed)?;
        let lock = Lock::new(&path).map_err(failed)?;
        let lock = lock.ok_or_else(|| {
            format!("another run uses the store {shown}; wait for its end, or name another file")
        })?;
        Ok(Self {
            stages: Mutex::new(read(given)?),
            path,
            secrets,
            time,
            lock: Some(lock),
        })
    }

    /// Reads the file, which stays as it is, also if there is none.
    pub fn compare(
        path: &Path,
        secrets: Secrets,
        time: String,
    ) -> std::result::Result<Self, String> {
        let stages = match path.exists() {
            true => read(path)?,
            false => IndexMap::new(),
        };
        Ok(Self {
            path: path.to_owned(),
            secrets,
            time,
            stages: Mutex::new(stages),
            lock: None,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn stages(&self) -> MutexGuard<'_, IndexMap<String, Rows>> {
        self.stages.lock().unwrap()
    }

    /// Puts the rows that are through in the file, and leaves the others there as they were.
    pub fn save(&self) -> Result<()> {
        if self.lock.is_none() {
            return Ok(());
        }
        let mut stages = self.stages();
        let mut is_new = false;
        for rows in stages.values_mut() {
            rows.latest.clear();
            for (key, row, is_through) in std::mem::take(&mut rows.came) {
                if !is_through.load(Ordering::Relaxed) {
                    continue;
                }
                is_new = true;
                let seen = self.time.clone();
                let kept = Kept { seen, row };
                match rows.places.get(&key) {
                    Some(place) => rows.old[*place] = kept,
                    None => {
                        rows.places.insert(key, rows.old.len());
                        rows.old.push(kept);
                    }
                }
            }
        }
        if !is_new {
            return Ok(());
        }
        let mut text = format!("{HEAD}\n");
        for (stage, rows) in &*stages {
            for Kept { seen, row } in &rows.old {
                let line = json!({ "stage": stage, "seen": seen, "row": row });
                text += &format!("{line}\n");
            }
        }
        replace_file(&self.path, &text).map_err(|e| {
            let message = format!("cannot write the store {}: {e}", self.path.display());
            Error::new(Code::StoreFailed, message)
        })
    }
}

/// What the stages have in a file.
fn read(path: &Path) -> std::result::Result<IndexMap<String, Rows>, String> {
    let shown = path.display();
    let failed = |e: std::io::Error| format!("cannot use the store {shown}: {e}");
    let text = fs::read(path).map_err(failed)?;
    let text = String::from_utf8(text).unwrap_or_default();
    let mut lines = text.lines().enumerate();
    let head = lines
        .next()
        .and_then(|(_, line)| serde_json::from_str(line).ok());
    let head: Value = head.unwrap_or_default();
    if head["rado"] != "store" {
        return Err(format!(
            "{shown} is no store of rado, so it is left as it is; name another file, or one \
                 that is not there yet"
        ));
    }
    if head["version"] != 1 {
        return Err(format!("a newer rado wrote the store {shown}"));
    }
    let mut stages = IndexMap::<String, Rows>::new();
    for (i, line) in lines.filter(|(_, line)| !line.trim().is_empty()) {
        let (stage, kept) = read_line(line).ok_or_else(|| {
            format!(
                "line {} of the store {shown} is damaged; mend or delete it",
                i + 1
            )
        })?;
        stages.entry(stage).or_default().old.push(kept);
    }
    Ok(stages)
}

/// How many rows the file of `--store` keeps, or `None` if there is no file yet. One that is
/// something else is an error.
pub fn store_rows(path: &Path) -> std::result::Result<Option<usize>, String> {
    if !path.exists() {
        return Ok(None);
    }
    Ok(Some(read(path)?.values().map(|rows| rows.old.len()).sum()))
}

/// Forgets all rows in the file of `--store`, so that all are new for the next run. One that is
/// something else, or that a run uses, stays as it is.
pub fn empty_store(path: &Path) -> std::result::Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let file = StoreFile::open(path, Secrets::default(), String::new())?;
    replace_file(&file.path, &format!("{HEAD}\n"))
        .map_err(|e| format!("cannot empty the store {}: {e}", path.display()))
}

fn read_line(line: &str) -> Option<(String, Kept)> {
    let mut line: Value = serde_json::from_str(line).ok()?;
    let stage = line["stage"].as_str()?.to_owned();
    let seen = line["seen"].as_str()?.to_owned();
    let Value::Object(row) = line["row"].take() else {
        return None;
    };
    Some((stage, Kept { seen, row }))
}

/// The stage at work.
pub struct Storing<'f> {
    id: &'f str,
    store: &'f Store,
    /// Without one, all rows are new.
    file: Option<Arc<StoreFile>>,
    /// Whether rows of this run have the same key, but are not the same.
    is_mixed: AtomicBool,
}

impl<'f> Storing<'f> {
    pub fn new(id: &'f str, store: &'f Store, file: Option<Arc<StoreFile>>) -> Self {
        if let Some(file) = &file {
            let mut stages = file.stages();
            let rows = stages.entry(id.to_owned()).or_default();
            let places = rows.old.iter().enumerate();
            rows.places = places
                .map(|(place, kept)| (key_of(&kept.row, &store.by), place))
                .collect();
        }
        Self {
            id,
            store,
            file,
            is_mixed: AtomicBool::new(false),
        }
    }

    /// What the person should know of the rows until now.
    pub fn warning(&self) -> Option<String> {
        self.is_mixed.swap(false, Ordering::Relaxed).then(|| {
            format!(
                "{}: rows of this run have the same {}, but are not the same otherwise, so they may \
                 count as changed in every run; add a field to `by` that tells them apart",
                self.id,
                self.store.by.join(" and ")
            )
        })
    }

    /// Keeps the row, and gives it back if it goes on.
    pub fn take(&self, mut row: Row) -> Option<Row> {
        let (change, ticket) = match &self.file {
            Some(file) => {
                let (change, ticket) = self.keep(&row, file);
                (change, Some(ticket))
            }
            None => (Change::New, None),
        };
        let ticket = Tickets(ticket.into_iter().map(Arc::new).collect());
        if !self.store.only.is_empty() && !self.store.only.contains(&change) {
            ticket.done();
            return None;
        }
        row.tickets.add(ticket);
        if let Some(to) = &self.store.to {
            row.insert(to.clone(), word(change).into());
        }
        Some(row)
    }

    fn keep(&self, row: &Row, file: &StoreFile) -> (Change, Ticket) {
        // Compared as it is kept, or a row with a secret would always be changed.
        let mut fields = row.fields.clone();
        file.secrets.mask_all(&mut fields);
        let key = key_of(&fields, &self.store.by);
        let mut stages = file.stages();
        let rows = &mut stages[self.id];
        let last = match rows.latest.get(&key) {
            Some(at) => Some(&rows.came[*at].1),
            None => rows.places.get(&key).map(|place| &rows.old[*place].row),
        };
        let change = match last {
            None => Change::New,
            Some(last) if self.is_same(&fields, last) => Change::Same,
            Some(_) => Change::Changed,
        };
        if change == Change::Changed && rows.latest.contains_key(&key) {
            self.is_mixed.store(true, Ordering::Relaxed);
        }
        let is_through = Arc::new(AtomicBool::new(false));
        rows.latest.insert(key.clone(), rows.came.len());
        rows.came.push((key, fields, is_through.clone()));
        let is_lost = AtomicBool::new(false);
        (
            change,
            Ticket {
                is_through,
                is_lost,
            },
        )
    }

    fn is_same(&self, row: &Map<String, Value>, last: &Map<String, Value>) -> bool {
        let mut fields = row.iter();
        fields.all(|(name, value)| {
            let before = last.get(name).unwrap_or(&Value::Null);
            self.store.ignore.contains(name) || key([value]) == key([before])
        })
    }
}

fn word(change: Change) -> &'static str {
    match change {
        Change::New => "new",
        Change::Changed => "changed",
        Change::Same => "same",
    }
}

fn key_of(row: &Map<String, Value>, by: &[String]) -> String {
    key(by.iter().map(|name| row.get(name).unwrap_or(&Value::Null)))
}

/// Keeps other runs from the file. The system ends it with the program, whatever happens to that.
#[derive(Debug)]
struct Lock {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    _file: Option<File>,
    #[cfg(windows)]
    file: Option<(File, PathBuf)>,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Lock {
    /// `None` if another run has it.
    fn new(path: &Path) -> std::io::Result<Option<Self>> {
        use rustix::fs::{FlockOperation, flock};
        use std::os::unix::fs::MetadataExt;
        loop {
            let file = File::open(path)?;
            match flock(&file, FlockOperation::NonBlockingLockExclusive) {
                Ok(()) => {}
                Err(e) if e == rustix::io::Errno::WOULDBLOCK => return Ok(None),
                // Some file systems have no locks.
                Err(_) => return Ok(Some(Self { _file: None })),
            }
            // The run before may have replaced the file just now.
            let (ours, now) = (file.metadata()?, fs::metadata(path)?);
            if (ours.dev(), ours.ino()) == (now.dev(), now.ino()) {
                return Ok(Some(Self { _file: Some(file) }));
            }
        }
    }
}

#[cfg(windows)]
impl Lock {
    /// `None` if another run has it. The lock is a file beside it, since one that is open could not
    /// be replaced.
    fn new(path: &Path) -> std::io::Result<Option<Self>> {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARING_VIOLATION: i32 = 32;
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(".lock");
        let path = path.with_file_name(name);
        let mut options = File::options();
        options
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0);
        match options.open(&path) {
            Ok(file) => Ok(Some(Self {
                file: Some((file, path)),
            })),
            Err(e) if e.raw_os_error() == Some(SHARING_VIOLATION) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

#[cfg(windows)]
impl Drop for Lock {
    fn drop(&mut self) {
        if let Some((file, path)) = self.file.take() {
            drop(file);
            // It stays if another run has it by now.
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
impl Lock {
    fn new(_: &Path) -> std::io::Result<Option<Self>> {
        Ok(Some(Self {}))
    }
}
