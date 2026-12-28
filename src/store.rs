//! The todo folder on disk: reading it, and every change the app can make to it.
//!
//! Three rules keep the files safe when people, agents and the app all edit them:
//!
//! 1. Read before write. Every change reads the files fresh, finds its task again, and
//!    changes only that. Nothing is ever written from an old copy held in memory.
//! 2. One writer at a time. The window and the command line tool share a lock file.
//! 3. Whole files or nothing. A file is written beside the old one and swapped in, and a move
//!    between two files writes the file that gains the task first. A crash can leave a task
//!    in both files, never in neither.
//! 4. Never over a newer save. An editor does not take the lock. So right before a write,
//!    the files are checked against what was read. If one was saved in between, the change
//!    is made again on the new text.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::format::{Doc, TaskEntry, is_notes_path, sanitize};
use crate::model::{Date, List, Priority, Task, today};

/// The folder that holds the notes files.
pub const CONTEXT_DIR: &str = "context";
/// Where notes files go when they are set aside. The check for orphans does not look here.
pub const CONTEXT_ARCHIVE_DIR: &str = "context/archive";
const LOCK_FILE: &str = ".lock";
const AGENTS_FILE: &str = "AGENTS.md";

#[derive(Debug)]
pub enum Error {
    Io { path: PathBuf, source: io::Error },
    /// The task is no longer in the files.
    NotFound(String),
    /// More than one task has this id.
    Ambiguous { id: u32, count: usize },
    Invalid(String),
    /// Something else kept saving the files, so the change was not written.
    Busy,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Error::NotFound(what) => write!(f, "{what} was not found. It may have been changed or removed."),
            Error::Ambiguous { id, count } => {
                write!(f, "{count} tasks share id {id}. Run `todo check` to see them.")
            }
            Error::Invalid(why) => f.write_str(why),
            Error::Busy => f.write_str("The todo files kept changing, so nothing was written. Try again."),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// One task as shown in a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub list: List,
    pub task: Task,
    /// The line as it is in the file.
    pub raw: String,
    /// The 1-based line number in its file.
    pub line: usize,
    /// Whether indented lines sit under the task in the file.
    pub has_body: bool,
}

impl Item {
    /// What it takes to find this task again later.
    pub fn task_ref(&self) -> TaskRef {
        TaskRef {
            id: self.task.id,
            list: Some(self.list),
            raw: Some(self.raw.clone()),
        }
    }
}

/// Points at a task. The files may have changed since the task was shown, so a change finds
/// its task again by id, and falls back to the exact line when the id does not settle it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRef {
    pub id: Option<u32>,
    pub list: Option<List>,
    pub raw: Option<String>,
}

impl TaskRef {
    pub fn id(id: u32) -> TaskRef {
        TaskRef {
            id: Some(id),
            list: None,
            raw: None,
        }
    }

    fn describe(&self) -> String {
        match self.id {
            Some(id) => format!("Task {id}"),
            None => "The task".to_string(),
        }
    }
}

/// The fields of a task to change. A field left as `None` keeps its value, so a change made
/// by someone else to another field of the same task is not lost.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Patch {
    pub title: Option<String>,
    /// Replaces all tags.
    pub tags: Option<Vec<String>>,
    pub add_tags: Vec<String>,
    pub remove_tags: Vec<String>,
    /// `Some(None)` clears the priority.
    pub priority: Option<Option<Priority>>,
    /// `Some(None)` clears the due date.
    pub due: Option<Option<Date>>,
}

impl Patch {
    pub fn is_empty(&self) -> bool {
        *self == Patch::default()
    }

    /// The change that turns `before` into `after`, touching only the fields that differ.
    pub fn between(before: &Task, after: &Task) -> Patch {
        Patch {
            title: (before.title != after.title).then(|| after.title.clone()),
            tags: (before.tags != after.tags).then(|| after.tags.clone()),
            priority: (before.priority != after.priority).then_some(after.priority),
            due: (before.due != after.due).then_some(after.due),
            ..Patch::default()
        }
    }

    fn apply(&self, task: &mut Task) {
        if let Some(title) = &self.title {
            task.title = title.clone();
        }
        if let Some(tags) = &self.tags {
            task.tags = tags.clone();
        }
        let strip = |tag: &String| tag.trim().trim_start_matches('#').to_string();
        let remove: Vec<String> = self.remove_tags.iter().map(strip).collect();
        task.tags.retain(|tag| !remove.contains(tag));
        task.tags.extend(self.add_tags.iter().map(strip));
        if let Some(priority) = self.priority {
            task.priority = priority;
        }
        if let Some(due) = self.due {
            task.due = due;
        }
    }
}

/// When a file was last written and how long it is. `None` when it is not there.
type FileStamp = Option<(SystemTime, u64)>;

fn file_stamp(path: &Path) -> FileStamp {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Reads a list file.
///
/// An editor that saves in place first empties the file and then writes it. A file that is
/// empty and was touched a moment ago is most likely between those two steps. To act on it
/// would be to act on a list with nothing in it, so it is read again after a short wait. A
/// file that stays empty is taken as empty.
fn read_list_file(path: &Path) -> Result<String> {
    const WAIT: Duration = Duration::from_millis(10);
    const WAITS: u32 = 10;
    const FRESH: Duration = Duration::from_secs(1);
    let mut waited = 0;
    loop {
        let stamp = file_stamp(path);
        let text = match fs::read(path) {
            // Text that is not UTF-8 is read as far as it can be, not refused.
            Ok(bytes) => String::from_utf8(bytes)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(io_error(path)(e)),
        };
        let just_touched = stamp.is_some_and(|(modified, _)| modified.elapsed().is_ok_and(|age| age < FRESH));
        if !text.is_empty() || !just_touched || waited == WAITS {
            return Ok(text);
        }
        waited += 1;
        std::thread::sleep(WAIT);
    }
}

/// What the files looked like when they were read, to tell when they change.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stamp([FileStamp; 4]);

/// Everything in the three files, as read at one moment.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    lists: [Vec<Item>; 3],
    pub stamp: Stamp,
}

impl Snapshot {
    pub fn list(&self, list: List) -> &[Item] {
        &self.lists[list.index()]
    }

    pub fn all(&self) -> impl Iterator<Item = &Item> {
        self.lists.iter().flatten()
    }

    /// The task with this id. An error when none or several have it.
    pub fn find(&self, id: u32) -> Result<&Item> {
        let mut found = self.all().filter(|item| item.task.id == Some(id));
        match (found.next(), found.count()) {
            (Some(item), 0) => Ok(item),
            (Some(_), more) => Err(Error::Ambiguous { id, count: more + 1 }),
            (None, _) => Err(Error::NotFound(format!("Task {id}"))),
        }
    }
}

/// The three files, open for a change.
struct Docs {
    docs: [Doc; 3],
    /// The text of each file as read, to write only what changed.
    read: [String; 3],
    /// Whether each file was given a task in this change.
    gained: [bool; 3],
    /// The tasks taken out of each file in this change.
    lost: [Vec<TaskEntry>; 3],
}

impl Docs {
    fn doc(&self, list: List) -> &Doc {
        &self.docs[list.index()]
    }

    /// The text to write for each file, in an order that cannot lose a task.
    ///
    /// A file that loses a task is written only after every file that gains one. Where a file
    /// does both in one change, it is first written with the tasks it loses still in it, and
    /// written again at the end without them. A crash between any two writes can then leave a
    /// task in two files, which the check reports, and never in none.
    fn writes(&self) -> Vec<(List, String)> {
        let loses = |list: List| !self.lost[list.index()].is_empty();
        let both = |list: List| self.gained[list.index()] && loses(list);
        let text = |list: List| self.doc(list).to_text();
        let changed = |list: &List| text(*list) != self.read[list.index()];
        let mut writes = Vec::new();
        for list in List::ALL.into_iter().filter(|&list| both(list)) {
            let mut grown = self.doc(list).clone();
            for entry in &self.lost[list.index()] {
                grown.push(entry.clone());
            }
            writes.push((list, grown.to_text()));
        }
        let gains_or_edits = List::ALL.into_iter().filter(|&list| !loses(list)).filter(changed);
        writes.extend(gains_or_edits.map(|list| (list, text(list))));
        let loses_only = List::ALL.into_iter().filter(|&list| loses(list) && !both(list)).filter(changed);
        writes.extend(loses_only.map(|list| (list, text(list))));
        writes.extend(List::ALL.into_iter().filter(|&list| both(list)).map(|list| (list, text(list))));
        writes
    }

    fn next_id(&self) -> u32 {
        let ids = self.docs.iter().flat_map(|doc| doc.tasks()).filter_map(|(_, entry)| entry.task.id);
        ids.max().map_or(1, |max| max.saturating_add(1))
    }

    /// Finds the task a reference points at: by id when exactly one task has it, else by the
    /// exact line.
    fn locate(&self, task: &TaskRef) -> Result<(List, usize)> {
        let lists = || List::ALL.into_iter().flat_map(|list| {
            self.doc(list).tasks().map(move |(index, entry)| (list, index, entry))
        });
        let same_line = |list: List, entry: &TaskEntry| {
            task.raw.as_deref() == Some(entry.raw.as_str()) && task.list.is_none_or(|l| l == list)
        };
        if let Some(id) = task.id {
            let with_id: Vec<_> = lists().filter(|(_, _, entry)| entry.task.id == Some(id)).collect();
            match with_id.as_slice() {
                [(list, index, _)] => return Ok((*list, *index)),
                [] => {}
                several => {
                    let exact: Vec<_> = several.iter().filter(|(list, _, entry)| same_line(*list, entry)).collect();
                    return match exact.as_slice() {
                        [(list, index, _)] => Ok((*list, *index)),
                        _ => Err(Error::Ambiguous { id, count: several.len() }),
                    };
                }
            }
        }
        lists()
            .find(|(list, _, entry)| same_line(*list, entry))
            .map(|(list, index, _)| (list, index))
            .ok_or_else(|| Error::NotFound(task.describe()))
    }

    fn entry(&self, list: List, index: usize) -> &TaskEntry {
        self.doc(list).task(index).expect("located entries are tasks")
    }

    /// Rewrites one task in place.
    fn set(&mut self, list: List, index: usize, task: Task) {
        if self.entry(list, index).task != task {
            self.docs[list.index()].task_mut(index).expect("located entries are tasks").set(task);
        }
    }

    /// Adds a task to the end of a file.
    fn push(&mut self, list: List, entry: TaskEntry) {
        self.gained[list.index()] = true;
        self.docs[list.index()].push(entry);
    }

    /// Moves a task to another file, changed by `change`. The file that gains it is written
    /// first.
    fn transfer(&mut self, from: List, index: usize, to: List, change: impl FnOnce(&mut Task)) {
        let Some(taken) = self.docs[from.index()].remove(index) else {
            return;
        };
        let mut entry = taken.clone();
        let mut task = entry.task.clone();
        change(&mut task);
        entry.set(task);
        self.lost[from.index()].push(taken);
        self.push(to, entry);
    }

    /// Tidies what people and agents wrote by hand: gives an id to each task without one, and
    /// files a ticked task under done and an unticked one under todo. Ticking a box in any
    /// editor is then enough to complete a task.
    fn tidy(&mut self, today: Date) {
        let mut next = self.next_id();
        for list in List::ALL {
            let missing: Vec<usize> = (self.doc(list).tasks())
                .filter(|(_, entry)| entry.task.id.is_none())
                .map(|(index, _)| index)
                .collect();
            for index in missing {
                let mut task = self.entry(list, index).task.clone();
                task.id = Some(next);
                next = next.saturating_add(1);
                self.set(list, index, task);
            }
        }
        for (from, to) in [(List::Todo, List::Done), (List::Done, List::Todo)] {
            let misplaced: Vec<usize> = (self.doc(from).tasks())
                .filter(|(_, entry)| entry.task.done == (from == List::Todo))
                .map(|(index, _)| index)
                .collect();
            // The first to move is the first in the other file. Each move shifts the rest up.
            for (moved, index) in misplaced.into_iter().enumerate() {
                self.transfer(from, index - moved, to, |task| {
                    task.done_on = match to {
                        List::Done => task.done_on.or(Some(today)),
                        _ => None,
                    };
                });
            }
        }
    }

    fn needs_tidying(&self) -> bool {
        let no_id = self.docs.iter().flat_map(|doc| doc.tasks()).any(|(_, entry)| entry.task.id.is_none());
        let ticked = self.doc(List::Todo).tasks().any(|(_, entry)| entry.task.done);
        let unticked = self.doc(List::Done).tasks().any(|(_, entry)| !entry.task.done);
        no_id || ticked || unticked
    }

    fn items(&self) -> [Vec<Item>; 3] {
        List::ALL.map(|list| {
            let mut line = 1;
            let mut items = Vec::new();
            for entry in &self.doc(list).entries {
                match entry {
                    crate::format::Entry::Other(_) => line += 1,
                    crate::format::Entry::Task(entry) => {
                        items.push(Item {
                            list,
                            task: entry.task.clone(),
                            raw: entry.raw.clone(),
                            line,
                            has_body: !entry.body.is_empty(),
                        });
                        line += 1 + entry.body.len();
                    }
                }
            }
            items
        })
    }
}

/// A todo folder.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
    today: Option<Date>,
}

/// The folder to use: `MD_TODO_DIR` when set, else `_todos` in the home folder.
pub fn default_dir() -> PathBuf {
    match std::env::var_os("MD_TODO_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => std::env::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("_todos"),
    }
}

impl Store {
    /// Opens a todo folder, creating it and any of its files that are missing.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Store> {
        let store = Store {
            dir: dir.into(),
            today: None,
        };
        let context = store.dir.join(CONTEXT_DIR);
        fs::create_dir_all(&context).map_err(io_error(&context))?;
        let files = [
            (List::Todo.file_name(), "# Todo\n\n"),
            (List::Done.file_name(), "# Done\n\n"),
            (List::Archive.file_name(), "# Archive\n\n"),
            (AGENTS_FILE, crate::agents::AGENTS_MD),
        ];
        for (name, text) in files {
            let path = store.dir.join(name);
            // create_new never replaces a file that is already there.
            match File::options().write(true).create_new(true).open(&path) {
                Ok(mut file) => file.write_all(text.as_bytes()).map_err(io_error(&path))?,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(io_error(&path)(e)),
            }
        }
        Ok(store)
    }

    /// Uses `today` in place of the clock, for tests.
    pub fn with_today(mut self, today: Date) -> Store {
        self.today = Some(today);
        self
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path(&self, list: List) -> PathBuf {
        self.dir.join(list.file_name())
    }

    pub fn today(&self) -> Date {
        self.today.unwrap_or_else(today)
    }

    /// What the files look like now. Cheap: it reads no file contents.
    pub fn stamp(&self) -> Stamp {
        let [todo, done, archive] = List::ALL.map(|list| file_stamp(&self.path(list)));
        Stamp([todo, done, archive, file_stamp(&self.dir.join(CONTEXT_DIR))])
    }

    fn read(&self) -> Result<Docs> {
        let mut read = [String::new(), String::new(), String::new()];
        for list in List::ALL {
            read[list.index()] = read_list_file(&self.path(list))?;
        }
        Ok(Docs {
            docs: [Doc::parse(&read[0]), Doc::parse(&read[1]), Doc::parse(&read[2])],
            read,
            gained: [false; 3],
            lost: Default::default(),
        })
    }

    /// Whether every list file still holds the text that `docs` was read from.
    ///
    /// The text itself is compared, not the time of the last write: some disks keep that
    /// time only to the second.
    fn still_as_read(&self, docs: &Docs) -> bool {
        List::ALL.into_iter().all(|list| {
            let was = &docs.read[list.index()];
            match fs::read(self.path(list)) {
                Ok(bytes) => String::from_utf8_lossy(&bytes) == was.as_str(),
                Err(e) => e.kind() == io::ErrorKind::NotFound && was.is_empty(),
            }
        })
    }

    fn snapshot(&self, docs: &Docs) -> Snapshot {
        Snapshot {
            lists: docs.items(),
            stamp: self.stamp(),
        }
    }

    /// Reads all three files. Tidies them first when a hand edit left something to tidy.
    pub fn load(&self) -> Result<Snapshot> {
        // The stamp is taken first: a change made while reading then shows as a newer stamp.
        let stamp = self.stamp();
        let docs = self.read()?;
        if docs.needs_tidying() {
            return self.change(|_| Ok(())).map(|((), snapshot)| snapshot);
        }
        Ok(Snapshot {
            lists: docs.items(),
            stamp,
        })
    }

    /// Makes one change: takes the lock, reads the files fresh, tidies, runs `change`, and
    /// writes the files that differ from what was read.
    ///
    /// `change` can run more than once. An editor does not take the lock, so it may save
    /// between the read and the write. Writing then would undo its save. So the files are
    /// checked right before the write, and if one was saved, the change is made again from
    /// what is there now.
    fn change<R>(&self, mut change: impl FnMut(&mut Docs) -> Result<R>) -> Result<(R, Snapshot)> {
        const TRIES: u32 = 5;
        let _lock = self.lock();
        let mut tries = 0;
        loop {
            tries += 1;
            let mut docs = self.read()?;
            docs.tidy(self.today());
            let result = change(&mut docs)?;
            let writes = docs.writes();
            if !writes.is_empty() && !self.still_as_read(&docs) {
                if tries == TRIES {
                    return Err(Error::Busy);
                }
                continue;
            }
            for (list, text) in writes {
                write_atomic(&self.path(list), &text)?;
            }
            let snapshot = self.snapshot(&docs);
            return Ok((result, snapshot));
        }
    }

    /// Holds the lock until dropped. Where the lock cannot be taken, the change goes ahead
    /// without it: reading fresh before each write still keeps the window for a clash small.
    fn lock(&self) -> Option<File> {
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.dir.join(LOCK_FILE))
            .ok()?;
        file.lock().ok()?;
        Some(file)
    }

    /// Adds a task to todo. Returns its id.
    pub fn add(&self, mut task: Task) -> Result<(u32, Snapshot)> {
        let today = self.today();
        sanitize(&mut task, today);
        if task.title.is_empty() {
            return Err(Error::Invalid("A task needs a title.".into()));
        }
        self.change(|docs| {
            let id = docs.next_id();
            let task = Task {
                done: false,
                created: Some(today),
                done_on: None,
                archived_on: None,
                id: Some(id),
                notes: None,
                ..task.clone()
            };
            docs.push(List::Todo, TaskEntry::new(task));
            Ok(id)
        })
    }

    /// Makes one change to each of `tasks`, and writes them together: all of them, or none
    /// when one of them cannot be found.
    fn each(&self, tasks: &[TaskRef], change: impl Fn(&mut Docs, List, usize) -> Result<()>) -> Result<Snapshot> {
        self.change(|docs| {
            for task in tasks {
                // Found afresh for each task: a task moved before it shifts the ones after.
                let (list, index) = docs.locate(task)?;
                change(docs, list, index)?;
            }
            Ok(())
        })
        .map(|((), snapshot)| snapshot)
    }

    /// Changes some fields of a task.
    pub fn update(&self, task: &TaskRef, patch: &Patch) -> Result<Snapshot> {
        self.update_all(std::slice::from_ref(task), patch)
    }

    /// Changes the same fields of several tasks, in one write.
    pub fn update_all(&self, tasks: &[TaskRef], patch: &Patch) -> Result<Snapshot> {
        let today = self.today();
        self.each(tasks, |docs, list, index| {
            let mut changed = docs.entry(list, index).task.clone();
            patch.apply(&mut changed);
            sanitize(&mut changed, today);
            if changed.title.is_empty() {
                return Err(Error::Invalid("A task needs a title.".into()));
            }
            docs.set(list, index, changed);
            Ok(())
        })
    }

    /// Marks a task complete: it moves from todo to done. An archived task stays archived.
    pub fn complete(&self, task: &TaskRef) -> Result<Snapshot> {
        self.complete_all(std::slice::from_ref(task))
    }

    /// Marks several tasks complete, in one write.
    pub fn complete_all(&self, tasks: &[TaskRef]) -> Result<Snapshot> {
        let today = self.today();
        let done = |task: &mut Task| {
            task.done = true;
            task.done_on = task.done_on.or(Some(today));
        };
        self.each(tasks, |docs, list, index| {
            match list {
                List::Todo => docs.transfer(list, index, List::Done, done),
                List::Done => {}
                List::Archive => {
                    let mut task = docs.entry(list, index).task.clone();
                    done(&mut task);
                    docs.set(list, index, task);
                }
            }
            Ok(())
        })
    }

    /// Marks a task incomplete: it moves from done back to todo.
    pub fn reopen(&self, task: &TaskRef) -> Result<Snapshot> {
        self.reopen_all(std::slice::from_ref(task))
    }

    /// Marks several tasks incomplete, in one write.
    pub fn reopen_all(&self, tasks: &[TaskRef]) -> Result<Snapshot> {
        let open = |task: &mut Task| {
            task.done = false;
            task.done_on = None;
        };
        self.each(tasks, |docs, list, index| {
            match list {
                List::Done => docs.transfer(list, index, List::Todo, open),
                List::Todo => {}
                List::Archive => {
                    let mut task = docs.entry(list, index).task.clone();
                    open(&mut task);
                    docs.set(list, index, task);
                }
            }
            Ok(())
        })
    }

    /// Moves a task from todo or done to the archive. Its checkbox is kept, so that
    /// unarchiving knows where it came from.
    pub fn archive(&self, task: &TaskRef) -> Result<Snapshot> {
        self.archive_all(std::slice::from_ref(task))
    }

    /// Moves several tasks to the archive, in one write.
    pub fn archive_all(&self, tasks: &[TaskRef]) -> Result<Snapshot> {
        let today = self.today();
        self.each(tasks, |docs, list, index| {
            if list != List::Archive {
                docs.transfer(list, index, List::Archive, |task| task.archived_on = Some(today));
            }
            Ok(())
        })
    }

    /// Moves a task out of the archive: to done when it is ticked, else to todo.
    pub fn unarchive(&self, task: &TaskRef) -> Result<Snapshot> {
        self.unarchive_all(std::slice::from_ref(task))
    }

    /// Moves several tasks out of the archive, in one write.
    pub fn unarchive_all(&self, tasks: &[TaskRef]) -> Result<Snapshot> {
        self.each(tasks, |docs, list, index| {
            if list == List::Archive {
                let to = if docs.entry(list, index).task.done { List::Done } else { List::Todo };
                docs.transfer(list, index, to, |task| task.archived_on = None);
            }
            Ok(())
        })
    }

    /// Where a notes link leads, when it stays inside the todo folder.
    ///
    /// A link is text anyone can write into a task line, so one that climbs out of the folder
    /// or names an absolute path is refused: the app would otherwise show, and overwrite, any
    /// file a line pointed it at.
    pub fn notes_path(&self, link: &str) -> Option<PathBuf> {
        let path = Path::new(link);
        let inside = is_notes_path(link) && path.components().all(|part| matches!(part, Component::Normal(_)));
        inside.then(|| self.dir.join(path))
    }

    /// The notes of a task, empty when it has none.
    pub fn notes(&self, task: &Task) -> Result<String> {
        let Some(link) = &task.notes else {
            return Ok(String::new());
        };
        let path = self
            .notes_path(link)
            .ok_or_else(|| Error::Invalid(format!("The notes link `{link}` leads outside the todo folder.")))?;
        match fs::read(&path) {
            Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(io_error(&path)(e)),
        }
    }

    /// Replaces the notes of a task. The first notes create the file and link it from the task.
    pub fn set_notes(&self, task: &TaskRef, text: &str) -> Result<Snapshot> {
        self.write_notes(task, |_| text.to_string())
    }

    /// Adds a paragraph to the end of a task's notes.
    pub fn append_note(&self, task: &TaskRef, text: &str) -> Result<Snapshot> {
        self.write_notes(task, |old| {
            let old = old.trim_end();
            match old.is_empty() {
                true => format!("{}\n", text.trim_end()),
                false => format!("{old}\n\n{}\n", text.trim_end()),
            }
        })
    }

    fn write_notes(&self, task: &TaskRef, text: impl Fn(&str) -> String) -> Result<Snapshot> {
        // The link of the notes file, once it is written. A second try of the change must
        // not write the notes again: an appended note would then be there twice.
        let mut written: Option<String> = None;
        self.change(|docs| {
            let (list, index) = docs.locate(task)?;
            let mut changed = docs.entry(list, index).task.clone();
            if let Some(link) = &written {
                changed.notes = Some(link.clone());
                docs.set(list, index, changed);
                return Ok(());
            }
            let old = self.notes(&changed)?;
            let mut new = text(&old);
            // A text file ends with a line break. Editors and diffs expect one.
            if !new.is_empty() && !new.ends_with('\n') {
                new.push('\n');
            }
            let link = match &changed.notes {
                Some(link) => link.clone(),
                // No notes and nothing to write: no file is made.
                None if new.trim().is_empty() => return Ok(()),
                None => self.new_notes_link(&changed),
            };
            let path = self
                .notes_path(&link)
                .ok_or_else(|| Error::Invalid(format!("The notes link `{link}` leads outside the todo folder.")))?;
            // The file first, then the link: a crash leaves a file no task links to, which the
            // check finds, and never a link to nothing.
            if new != old || !path.exists() {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(io_error(parent))?;
                }
                write_atomic(&path, &new)?;
            }
            written = Some(link.clone());
            changed.notes = Some(link);
            docs.set(list, index, changed);
            Ok(())
        })
        .map(|((), snapshot)| snapshot)
    }

    /// A notes file name that is not taken: the task's id, then its title in plain letters.
    fn new_notes_link(&self, task: &Task) -> String {
        let id = task.id.map_or_else(|| "task".to_string(), |id| id.to_string());
        let slug = slug(&task.title);
        let mut link = format!("{CONTEXT_DIR}/{id}-{slug}.md");
        let mut n = 2;
        while self.dir.join(&link).exists() {
            link = format!("{CONTEXT_DIR}/{id}-{slug}-{n}.md");
            n += 1;
        }
        link
    }

    /// Points a task at a notes file that is already in the folder.
    pub fn link_notes(&self, task: &TaskRef, link: &str) -> Result<Snapshot> {
        let exists = self.notes_path(link).is_some_and(|path| path.is_file());
        if !exists {
            return Err(Error::Invalid(format!("There is no notes file at `{link}`.")));
        }
        self.change(|docs| {
            let (list, index) = docs.locate(task)?;
            let mut changed = docs.entry(list, index).task.clone();
            changed.notes = Some(link.to_string());
            docs.set(list, index, changed);
            Ok(())
        })
        .map(|((), snapshot)| snapshot)
    }

    /// Removes the notes link from a task. The file, if there is one, stays.
    pub fn unlink_notes(&self, task: &TaskRef) -> Result<Snapshot> {
        self.change(|docs| {
            let (list, index) = docs.locate(task)?;
            let mut changed = docs.entry(list, index).task.clone();
            changed.notes = None;
            docs.set(list, index, changed);
            Ok(())
        })
        .map(|((), snapshot)| snapshot)
    }

    /// Gives a task a new id, for when two tasks share one. Returns the new id.
    pub fn renumber(&self, task: &TaskRef) -> Result<(u32, Snapshot)> {
        self.change(|docs| {
            let (list, index) = docs.locate(task)?;
            let id = docs.next_id();
            let mut changed = docs.entry(list, index).task.clone();
            changed.id = Some(id);
            docs.set(list, index, changed);
            Ok(id)
        })
    }

    /// Sets a notes file aside in `context/archive`. Returns its new place.
    pub fn archive_notes(&self, link: &str) -> Result<String> {
        let from = self
            .notes_path(link)
            .filter(|path| path.is_file())
            .ok_or_else(|| Error::Invalid(format!("There is no notes file at `{link}`.")))?;
        let _lock = self.lock();
        let folder = self.dir.join(CONTEXT_ARCHIVE_DIR);
        fs::create_dir_all(&folder).map_err(io_error(&folder))?;
        let name = from.file_name().and_then(|name| name.to_str()).unwrap_or("notes.md");
        let (stem, extension) = name.rsplit_once('.').unwrap_or((name, "md"));
        let mut to = format!("{CONTEXT_ARCHIVE_DIR}/{name}");
        let mut n = 2;
        while self.dir.join(&to).exists() {
            to = format!("{CONTEXT_ARCHIVE_DIR}/{stem}-{n}.{extension}");
            n += 1;
        }
        fs::rename(&from, self.dir.join(&to)).map_err(io_error(&from))?;
        Ok(to)
    }
}

/// A title as a short file name: lowercase letters and digits, joined by dashes.
fn slug(title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.chars().count() >= 40 {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() { "task".to_string() } else { slug.to_string() }
}

/// Writes a whole file so that a reader sees the old text or the new, never half of each:
/// the text goes to a new file beside the old one, which then takes its place.
fn write_atomic(path: &Path, text: &str) -> Result<()> {
    // Where the path is a link to a file kept elsewhere, the file is replaced, not the link.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let name = target.file_name().and_then(|name| name.to_str()).unwrap_or("file");
    let temp = target.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let write = || -> io::Result<()> {
        let mut file = File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        if let Ok(meta) = fs::metadata(&target) {
            file.set_permissions(meta.permissions())?;
        }
        file.sync_all()?;
        fs::rename(&temp, &target)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&temp);
        io_error(&target)(e)
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::format::parse_date;

    /// A fresh todo folder that is removed when the test ends.
    pub(crate) struct Temp(pub Store);

    impl Temp {
        pub(crate) fn new() -> Temp {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let name = format!("md-todo-test-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
            let dir = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&dir);
            Temp(Store::open(&dir).unwrap().with_today(parse_date("2026-12-28").unwrap()))
        }

        pub(crate) fn read(&self, name: &str) -> String {
            fs::read_to_string(self.0.dir().join(name)).unwrap()
        }

        pub(crate) fn write(&self, name: &str, text: &str) {
            let path = self.0.dir().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(self.0.dir());
        }
    }

    fn titled(title: &str) -> Task {
        Task {
            title: title.into(),
            ..Task::default()
        }
    }

    #[test]
    fn opening_creates_the_folder_once() {
        let temp = Temp::new();
        assert_eq!(temp.read("todo.md"), "# Todo\n\n");
        assert_eq!(temp.read("done.md"), "# Done\n\n");
        assert_eq!(temp.read("archive.md"), "# Archive\n\n");
        assert!(temp.read("AGENTS.md").contains("todo.md"));
        assert!(temp.0.dir().join("context").is_dir());

        temp.write("todo.md", "mine\n");
        temp.write("AGENTS.md", "edited\n");
        Store::open(temp.0.dir()).unwrap();
        assert_eq!(temp.read("todo.md"), "mine\n");
        assert_eq!(temp.read("AGENTS.md"), "edited\n");
    }

    #[test]
    fn a_task_goes_through_every_list_and_back() {
        let temp = Temp::new();
        let store = &temp.0;
        let (id, _) = store.add(titled("Renew passport #personal P1 due:tomorrow")).unwrap();
        assert_eq!(id, 1);
        let line = "- [ ] Renew passport #personal P1 due:2026-12-29 created:2026-12-28 id:1\n";
        assert_eq!(temp.read("todo.md"), format!("# Todo\n\n{line}"));

        let task = TaskRef::id(1);
        store.complete(&task).unwrap();
        assert_eq!(temp.read("todo.md"), "# Todo\n\n");
        let done = "- [x] Renew passport #personal P1 due:2026-12-29 created:2026-12-28 done:2026-12-28 id:1\n";
        assert_eq!(temp.read("done.md"), format!("# Done\n\n{done}"));

        store.archive(&task).unwrap();
        assert_eq!(temp.read("done.md"), "# Done\n\n");
        let archived = "- [x] Renew passport #personal P1 due:2026-12-29 created:2026-12-28 done:2026-12-28 archived:2026-12-28 id:1\n";
        assert_eq!(temp.read("archive.md"), format!("# Archive\n\n{archived}"));

        // A ticked task comes back to done, where it was archived from.
        store.unarchive(&task).unwrap();
        assert_eq!(temp.read("archive.md"), "# Archive\n\n");
        assert_eq!(temp.read("done.md"), format!("# Done\n\n{done}"));

        store.reopen(&task).unwrap();
        assert_eq!(temp.read("done.md"), "# Done\n\n");
        assert_eq!(temp.read("todo.md"), format!("# Todo\n\n{line}"));

        // An open task archived from todo comes back to todo.
        store.archive(&task).unwrap();
        let snapshot = store.unarchive(&task).unwrap();
        assert_eq!(temp.read("todo.md"), format!("# Todo\n\n{line}"));
        assert_eq!(snapshot.list(List::Todo).len(), 1);
        assert_eq!(snapshot.find(1).unwrap().line, 3);
    }

    #[test]
    fn repeating_a_change_does_nothing_more() {
        let temp = Temp::new();
        let store = &temp.0;
        store.add(titled("One")).unwrap();
        let task = TaskRef::id(1);
        store.complete(&task).unwrap();
        let once = temp.read("done.md");
        store.complete(&task).unwrap();
        assert_eq!(temp.read("done.md"), once);
        store.reopen(&task).unwrap();
        store.reopen(&task).unwrap();
        store.unarchive(&task).unwrap();
        assert_eq!(temp.read("todo.md"), "# Todo\n\n- [ ] One created:2026-12-28 id:1\n");
    }

    #[test]
    fn an_update_changes_only_its_fields_and_its_line() {
        let temp = Temp::new();
        let store = &temp.0;
        temp.write("todo.md", "# Todo\n\nkeep   this line\n- [ ] One   spaced #a id:1\n  a body line\n* [ ] Two id:2\n");
        let shown = store.load().unwrap();
        let one = shown.find(1).unwrap().clone();

        // Someone else changes the same task after it was shown.
        temp.write("todo.md", "# Todo\n\nkeep   this line\n- [ ] One   spaced #a P2 id:1\n  a body line\n* [ ] Two id:2\n");
        let patch = Patch {
            due: Some(parse_date("2027-01-05")),
            add_tags: vec!["#b".into()],
            ..Patch::default()
        };
        store.update(&one.task_ref(), &patch).unwrap();
        // Their priority is kept, and the untouched lines are byte for byte the same.
        assert_eq!(
            temp.read("todo.md"),
            "# Todo\n\nkeep   this line\n- [ ] One   spaced #a #b P2 due:2027-01-05 id:1\n  a body line\n* [ ] Two id:2\n"
        );

        let clear = Patch {
            title: Some("One P0".into()),
            tags: Some(vec![]),
            due: Some(None),
            ..Patch::default()
        };
        store.update(&TaskRef::id(1), &clear).unwrap();
        assert!(temp.read("todo.md").contains("\n- [ ] One P0 id:1\n  a body line\n"));

        let empty = Patch { title: Some("  #x ".into()), ..Patch::default() };
        assert!(matches!(store.update(&TaskRef::id(1), &empty), Err(Error::Invalid(_))));
        assert!(matches!(store.update(&TaskRef::id(99), &clear), Err(Error::NotFound(_))));
    }

    #[test]
    fn the_body_moves_with_its_task() {
        let temp = Temp::new();
        let store = &temp.0;
        temp.write("todo.md", "- [ ] One id:1\n  detail\n\n  - [ ] sub\n- [ ] Two id:2\n");
        store.complete(&TaskRef::id(1)).unwrap();
        assert_eq!(temp.read("todo.md"), "- [ ] Two id:2\n");
        assert_eq!(temp.read("done.md"), "# Done\n\n- [x] One done:2026-12-28 id:1\n  detail\n\n  - [ ] sub\n");
    }

    #[test]
    fn hand_edits_are_tidied_on_load() {
        let temp = Temp::new();
        let store = &temp.0;
        // No ids, and a box ticked in an editor.
        temp.write("todo.md", "# Todo\n\n- [ ] One\n- [x] Two id:7\n- [ ] Three\n- [x] Four\n");
        temp.write("done.md", "# Done\n\n- [ ] Reopened by hand done:2026-01-01 id:3\n");
        let snapshot = store.load().unwrap();
        assert_eq!(temp.read("todo.md"), "# Todo\n\n- [ ] One id:8\n- [ ] Three id:9\n- [ ] Reopened by hand id:3\n");
        assert_eq!(
            temp.read("done.md"),
            "# Done\n\n- [x] Two done:2026-12-28 id:7\n- [x] Four done:2026-12-28 id:10\n"
        );
        assert_eq!(snapshot.list(List::Todo).len(), 3);
        assert_eq!(snapshot.list(List::Done).len(), 2);

        // Tidy files are left alone: loading again writes nothing.
        let before = store.stamp();
        store.load().unwrap();
        assert_eq!(store.stamp(), before);
        assert_eq!(snapshot.stamp, before);
    }

    #[test]
    fn a_shared_id_needs_the_exact_line() {
        let temp = Temp::new();
        let store = &temp.0;
        temp.write("todo.md", "- [ ] One id:1\n- [ ] Other id:1\n");
        let snapshot = store.load().unwrap();
        assert!(matches!(store.complete(&TaskRef::id(1)), Err(Error::Ambiguous { id: 1, count: 2 })));
        assert!(matches!(snapshot.find(1), Err(Error::Ambiguous { id: 1, count: 2 })));

        let other = snapshot.list(List::Todo)[1].task_ref();
        let (id, _) = store.renumber(&other).unwrap();
        assert_eq!(id, 2);
        assert_eq!(temp.read("todo.md"), "- [ ] One id:1\n- [ ] Other id:2\n");
        store.complete(&TaskRef::id(1)).unwrap();
        assert_eq!(temp.read("todo.md"), "- [ ] Other id:2\n");
    }

    #[test]
    fn notes_get_a_file_and_a_link() {
        let temp = Temp::new();
        let store = &temp.0;
        store.add(titled("Renew my Passport! (2027)")).unwrap();
        let task = TaskRef::id(1);

        // Empty notes make no file.
        let snapshot = store.set_notes(&task, "  \n").unwrap();
        assert_eq!(snapshot.find(1).unwrap().task.notes, None);

        let snapshot = store.set_notes(&task, "Two photos.\n").unwrap();
        let link = "context/1-renew-my-passport-2027.md";
        assert_eq!(snapshot.find(1).unwrap().task.notes.as_deref(), Some(link));
        assert_eq!(temp.read(link), "Two photos.\n");
        assert!(temp.read("todo.md").ends_with(&format!("id:1 [notes]({link})\n")));

        let snapshot = store.append_note(&task, "Form DS-82.").unwrap();
        assert_eq!(temp.read(link), "Two photos.\n\nForm DS-82.\n");
        assert_eq!(store.notes(&snapshot.find(1).unwrap().task).unwrap(), "Two photos.\n\nForm DS-82.\n");

        // The link holds through every move, and a rename keeps the file name.
        store.update(&task, &Patch { title: Some("Passport".into()), ..Patch::default() }).unwrap();
        store.complete(&task).unwrap();
        let snapshot = store.archive(&task).unwrap();
        assert_eq!(snapshot.find(1).unwrap().task.notes.as_deref(), Some(link));
        assert_eq!(store.notes(&snapshot.find(1).unwrap().task).unwrap(), "Two photos.\n\nForm DS-82.\n");
    }

    #[test]
    fn a_first_note_can_be_appended() {
        let temp = Temp::new();
        let store = &temp.0;
        store.add(titled("???")).unwrap();
        store.append_note(&TaskRef::id(1), "Found it.\n\n").unwrap();
        assert_eq!(temp.read("context/1-task.md"), "Found it.\n");

        // A name that is taken is not reused.
        store.add(titled("???")).unwrap();
        temp.write("context/2-task.md", "someone else's");
        store.set_notes(&TaskRef::id(2), "mine").unwrap();
        assert_eq!(temp.read("context/2-task.md"), "someone else's");
        // Notes always end with a line break.
        assert_eq!(temp.read("context/2-task-2.md"), "mine\n");
    }

    #[test]
    fn a_save_made_during_a_change_is_kept() {
        let temp = Temp::new();
        let store = &temp.0;
        store.add(titled("First")).unwrap();
        let mut tries = 0;
        let ((), snapshot) = store
            .change(|docs| {
                tries += 1;
                if tries == 1 {
                    // An editor, which takes no lock, saves a new line just after the read.
                    temp.write("todo.md", "# Todo\n\n- [ ] First created:2026-12-28 id:1\n- [ ] From the editor id:7\n");
                }
                let (list, index) = docs.locate(&TaskRef::id(1))?;
                let mut task = docs.entry(list, index).task.clone();
                task.title = "First, renamed".into();
                docs.set(list, index, task);
                Ok(())
            })
            .unwrap();
        assert_eq!(tries, 2);
        let both = "# Todo\n\n- [ ] First, renamed created:2026-12-28 id:1\n- [ ] From the editor id:7\n";
        assert_eq!(temp.read("todo.md"), both);
        assert_eq!(snapshot.list(List::Todo).len(), 2);
    }

    #[test]
    fn a_note_is_appended_once_when_the_change_is_made_twice() {
        let temp = Temp::new();
        let store = &temp.0;
        store.add(titled("Call the bank")).unwrap();
        store.append_note(&TaskRef::id(1), "They open at nine.").unwrap();
        // The next append meets a save by an editor, so its change runs twice.
        let saved = std::cell::Cell::new(false);
        let text = |old: &str| {
            if !saved.replace(true) {
                temp.write("todo.md", &format!("{}- [ ] From the editor id:9\n", temp.read("todo.md")));
            }
            format!("{}\nAsk for Dana.\n", old.trim_end())
        };
        store.write_notes(&TaskRef::id(1), text).unwrap();
        assert_eq!(temp.read("context/1-call-the-bank.md"), "They open at nine.\nAsk for Dana.\n");
        assert!(temp.read("todo.md").ends_with("- [ ] From the editor id:9\n"));
    }

    #[test]
    fn files_that_keep_changing_are_left_alone() {
        let temp = Temp::new();
        let store = &temp.0;
        let mut saves = 0;
        let result = store.change(|docs| {
            saves += 1;
            temp.write("todo.md", &format!("# Todo\n\n- [ ] Editor save {saves} id:1\n"));
            docs.push(List::Todo, TaskEntry::new(titled("Ours")));
            Ok(())
        });
        assert!(matches!(result, Err(Error::Busy)), "{result:?}");
        // Nothing of ours was written over the editor's last save.
        assert_eq!(temp.read("todo.md"), "# Todo\n\n- [ ] Editor save 5 id:1\n");
    }

    #[test]
    fn a_file_emptied_by_a_save_in_progress_is_waited_for() {
        let temp = Temp::new();
        let store = &temp.0;
        store.add(titled("Keep me")).unwrap();
        let text = temp.read("todo.md");
        // An editor saving in place: the file is emptied, and its text comes a moment later.
        temp.write("todo.md", "");
        let path = store.path(List::Todo);
        let editor = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            fs::write(path, text).unwrap();
        });
        // Adding now must not start a new list in place of the old one.
        let (id, snapshot) = store.add(titled("Added during the save")).unwrap();
        editor.join().unwrap();
        assert_eq!(id, 2);
        let titles: Vec<_> = snapshot.list(List::Todo).iter().map(|item| item.task.title.as_str()).collect();
        assert_eq!(titles, ["Keep me", "Added during the save"]);
    }

    #[test]
    fn a_file_that_stays_empty_is_an_empty_list() {
        let temp = Temp::new();
        let store = &temp.0;
        temp.write("todo.md", "");
        assert!(store.load().unwrap().list(List::Todo).is_empty());
        store.add(titled("First")).unwrap();
        assert_eq!(temp.read("todo.md"), "- [ ] First created:2026-12-28 id:1\n");
    }

    #[test]
    fn a_notes_link_cannot_leave_the_folder() {
        let temp = Temp::new();
        let store = &temp.0;
        let outside = temp.0.dir().with_extension("secret");
        fs::write(&outside, "secret").unwrap();
        let name = outside.file_name().unwrap().to_str().unwrap();
        for link in [format!("../{name}"), outside.to_str().unwrap().to_string(), "context/../../x.md".to_string()] {
            assert_eq!(store.notes_path(&link), None, "{link}");
            temp.write("todo.md", &format!("- [ ] Sneaky id:1 [notes]({link})\n"));
            let snapshot = store.load().unwrap();
            let task = &snapshot.find(1).unwrap().task;
            assert_eq!(task.notes.as_deref(), Some(link.as_str()));
            assert!(matches!(store.notes(task), Err(Error::Invalid(_))));
            assert!(matches!(store.set_notes(&TaskRef::id(1), "overwritten"), Err(Error::Invalid(_))));
            assert!(matches!(store.link_notes(&TaskRef::id(1), &link), Err(Error::Invalid(_))));
        }
        assert_eq!(fs::read_to_string(&outside).unwrap(), "secret");
        fs::remove_file(outside).unwrap();
    }

    #[test]
    fn a_task_changed_elsewhere_is_found_again_or_reported() {
        let temp = Temp::new();
        let store = &temp.0;
        store.add(titled("One")).unwrap();
        let shown = store.load().unwrap().find(1).unwrap().task_ref();

        // An agent files it under done while the window still shows it under todo.
        store.complete(&TaskRef::id(1)).unwrap();
        store.complete(&shown).unwrap();
        assert_eq!(temp.read("done.md").matches("One").count(), 1);

        // It is deleted by hand: the change is refused, and nothing is written.
        temp.write("done.md", "# Done\n\n");
        assert!(matches!(store.archive(&shown), Err(Error::NotFound(_))));
        assert_eq!(temp.read("archive.md"), "# Archive\n\n");
    }

    #[test]
    fn several_tasks_change_in_one_write_or_not_at_all() {
        let temp = Temp::new();
        let store = &temp.0;
        for title in ["One", "Two", "Three"] {
            store.add(titled(title)).unwrap();
        }
        let refs = |ids: &[u32]| ids.iter().map(|&id| TaskRef::id(id)).collect::<Vec<_>>();
        let titles = |list: List| {
            let snapshot = store.load().unwrap();
            snapshot.list(list).iter().map(|item| item.task.title.clone()).collect::<Vec<_>>()
        };
        let urgent = Patch {
            priority: Some(Some(Priority::P0)),
            ..Patch::default()
        };
        store.update_all(&refs(&[1, 3]), &urgent).unwrap();
        let todo = temp.read("todo.md");
        assert!(todo.contains("One P0 ") && todo.contains("Three P0 ") && !todo.contains("Two P0"), "{todo}");

        // One of them is not there: the change is refused, and nothing is written.
        assert!(matches!(store.update_all(&refs(&[2, 9]), &urgent), Err(Error::NotFound(_))));
        assert!(matches!(store.complete_all(&refs(&[2, 9])), Err(Error::NotFound(_))));
        assert!(matches!(store.archive_all(&refs(&[2, 9])), Err(Error::NotFound(_))));
        assert_eq!(temp.read("todo.md"), todo);
        assert_eq!(temp.read("done.md"), "# Done\n\n");
        assert_eq!(temp.read("archive.md"), "# Archive\n\n");

        store.complete_all(&refs(&[1, 2])).unwrap();
        assert_eq!((titles(List::Todo), titles(List::Done)), (vec!["Three".to_string()], vec!["One".to_string(), "Two".to_string()]));
        store.archive_all(&refs(&[1, 3])).unwrap();
        assert_eq!(titles(List::Archive), ["One", "Three"]);
        assert_eq!((titles(List::Todo), titles(List::Done)), (vec![], vec!["Two".to_string()]));
        // A ticked task goes back to done, and the other to todo.
        store.unarchive_all(&refs(&[1, 3])).unwrap();
        assert_eq!((titles(List::Todo), titles(List::Done)), (vec!["Three".to_string()], vec!["Two".to_string(), "One".to_string()]));
        store.reopen_all(&refs(&[1, 2])).unwrap();
        assert_eq!(titles(List::Todo), ["Three", "One", "Two"]);
        assert!(titles(List::Done).is_empty() && titles(List::Archive).is_empty());
    }

    #[test]
    fn no_order_of_writes_can_lose_a_task() {
        let temp = Temp::new();
        let store = &temp.0;
        temp.write("todo.md", "- [ ] A id:1\n- [x] B id:2\n");
        temp.write("done.md", "- [ ] C id:3\n- [x] D id:4\n");
        // Tidying moves B to done and C to todo: both files gain a task and lose one.
        let mut docs = store.read().unwrap();
        docs.tidy(store.today());
        let (list, index) = docs.locate(&TaskRef::id(4)).unwrap();
        docs.transfer(list, index, List::Archive, |_| {});

        let count = |disk: &[String; 3], title: &str| {
            disk.iter().map(|text| text.matches(&format!("] {title} ")).count()).sum::<usize>()
        };
        // The disk after each write, as a crash would leave it.
        let mut disk = docs.read.clone();
        let writes = docs.writes();
        assert_eq!(writes.len(), 5);
        for (list, text) in writes {
            disk[list.index()] = text;
            for title in ["A", "B", "C", "D"] {
                assert!(count(&disk, title) >= 1, "{title} is in no file: {disk:?}");
            }
        }
        for title in ["A", "B", "C", "D"] {
            assert_eq!(count(&disk, title), 1, "{disk:?}");
        }
        assert_eq!(disk[List::Todo.index()], "- [ ] A id:1\n- [ ] C id:3\n");
        assert_eq!(disk[List::Done.index()], "- [x] B done:2026-12-28 id:2\n");
    }

    #[test]
    fn slugs_are_short_plain_names() {
        assert_eq!(slug("Renew passport"), "renew-passport");
        assert_eq!(slug("  ¿Qué tal? Ça va!  "), "qué-tal-ça-va");
        assert_eq!(slug("!!!"), "task");
        assert_eq!(slug(&"word ".repeat(30)).len(), 39);
        assert!(is_notes_path(&format!("context/1-{}.md", slug("a (b) c"))));
    }

    #[test]
    fn a_linked_file_is_written_through_its_link() {
        let temp = Temp::new();
        let store = &temp.0;
        let real = temp.0.dir().join("elsewhere.md");
        fs::write(&real, "# Todo\n\n").unwrap();
        fs::remove_file(store.path(List::Todo)).unwrap();
        std::os::unix::fs::symlink(&real, store.path(List::Todo)).unwrap();
        store.add(titled("One")).unwrap();
        assert!(fs::symlink_metadata(store.path(List::Todo)).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "# Todo\n\n- [ ] One created:2026-12-28 id:1\n");
    }
}
