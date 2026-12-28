//! Finds what hand edits can leave behind: notes files no task links to, links to files that
//! are not there, and tasks that share an id.

use std::collections::BTreeMap;
use std::fs;

use crate::store::{CONTEXT_DIR, Error, Item, Result, Snapshot, Store};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Issue {
    /// A notes file in `context/` that no task links to.
    OrphanNotes {
        /// Relative to the todo folder.
        path: String,
        /// The task whose id starts the file's name, when that task has no notes of its own.
        suggested: Option<Item>,
    },
    /// A task links to a notes file that is missing, or that is outside the todo folder.
    MissingNotes { task: Item },
    /// More than one task has this id.
    SharedId { id: u32, tasks: Vec<Item> },
}

impl Issue {
    /// One line for a person or an agent.
    pub fn describe(&self) -> String {
        let name = |item: &Item| match item.task.id {
            Some(id) => format!("task {id} \"{}\"", item.task.title),
            None => format!("\"{}\"", item.task.title),
        };
        match self {
            Issue::OrphanNotes { path, suggested: Some(task) } => {
                format!("{path}: no task links to this notes file. It looks like it belongs to {}.", name(task))
            }
            Issue::OrphanNotes { path, suggested: None } => {
                format!("{path}: no task links to this notes file.")
            }
            Issue::MissingNotes { task } => format!(
                "{}:{}: {} links to {}, which is not there.",
                task.list.file_name(),
                task.line,
                name(task),
                task.task.notes.as_deref().unwrap_or("a notes file"),
            ),
            Issue::SharedId { id, tasks } => {
                let places: Vec<String> =
                    tasks.iter().map(|task| format!("{}:{}", task.list.file_name(), task.line)).collect();
                format!("id {id} is used by {} tasks: {}.", tasks.len(), places.join(", "))
            }
        }
    }
}

impl Store {
    /// Whether the notes file a task links to is there.
    fn has_notes_file(&self, item: &Item) -> bool {
        let path = item.task.notes.as_deref().and_then(|link| self.notes_path(link));
        path.is_some_and(|path| path.is_file())
    }

    /// The notes files in `context/`, as links relative to the todo folder. Folders inside it,
    /// such as `context/archive`, are not looked into.
    fn notes_files(&self) -> Result<Vec<String>> {
        let folder = self.dir().join(CONTEXT_DIR);
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(Error::Io { path: folder, source }),
        };
        let mut files: Vec<String> = entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.ends_with(".md") && !name.starts_with('.'))
            .map(|name| format!("{CONTEXT_DIR}/{name}"))
            .collect();
        files.sort();
        Ok(files)
    }

    /// Looks for problems in the folder as `snapshot` shows it.
    pub fn check(&self, snapshot: &Snapshot) -> Result<Vec<Issue>> {
        let mut issues = Vec::new();

        let mut by_id: BTreeMap<u32, Vec<&Item>> = BTreeMap::new();
        for item in snapshot.all() {
            if let Some(id) = item.task.id {
                by_id.entry(id).or_default().push(item);
            }
        }
        for (&id, tasks) in by_id.iter().filter(|(_, tasks)| tasks.len() > 1) {
            issues.push(Issue::SharedId {
                id,
                tasks: tasks.iter().map(|&task| task.clone()).collect(),
            });
        }

        for item in snapshot.all().filter(|item| item.task.notes.is_some()) {
            if !self.has_notes_file(item) {
                issues.push(Issue::MissingNotes { task: item.clone() });
            }
        }

        for path in self.notes_files()? {
            if snapshot.all().any(|item| item.task.notes.as_deref() == Some(path.as_str())) {
                continue;
            }
            // A notes file is named for its task: `context/42-renew-passport.md`.
            let name = path.rsplit('/').next().unwrap_or(&path);
            let digits = name.len() - name.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let owner = name[..digits].parse().ok().and_then(|id: u32| match by_id.get(&id)?.as_slice() {
                [only] => Some(*only),
                _ => None,
            });
            issues.push(Issue::OrphanNotes {
                suggested: owner.filter(|item| !self.has_notes_file(item)).cloned(),
                path,
            });
        }
        Ok(issues)
    }

    /// Repairs what is safe to repair without asking, and says what it did:
    ///
    /// - A notes file named for a task that has no notes is linked to that task.
    /// - Of tasks that share an id, all but the first get a new one.
    ///
    /// Nothing is deleted. What is left needs a person's choice.
    pub fn fix(&self) -> Result<Vec<String>> {
        let mut done = Vec::new();
        let snapshot = self.load()?;
        for issue in self.check(&snapshot)? {
            match issue {
                Issue::OrphanNotes { path, suggested: Some(task) } => {
                    self.link_notes(&task.task_ref(), &path)?;
                    let id = task.task.id.map_or_else(String::new, |id| format!(" {id}"));
                    done.push(format!("Linked {path} to task{id}."));
                }
                Issue::SharedId { id, tasks } => {
                    for task in tasks.iter().skip(1) {
                        let (new, _) = self.renumber(&task.task_ref())?;
                        done.push(format!(
                            "Gave \"{}\" in {} the new id {new}. It shared id {id}.",
                            task.task.title,
                            task.list.file_name()
                        ));
                    }
                }
                Issue::OrphanNotes { suggested: None, .. } | Issue::MissingNotes { .. } => {}
            }
        }
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::List;
    use crate::store::tests::Temp;

    #[test]
    fn a_tidy_folder_has_no_issues() {
        let temp = Temp::new();
        let store = &temp.0;
        temp.write("todo.md", "- [ ] One id:1 [notes](context/1-one.md)\n- [ ] Two id:2\n");
        temp.write("context/1-one.md", "notes");
        temp.write("context/archive/9-old.md", "set aside");
        temp.write("context/.hidden.md", "");
        temp.write("context/readme.txt", "");
        assert_eq!(store.check(&store.load().unwrap()).unwrap(), []);
    }

    #[test]
    fn it_finds_and_fixes_what_hand_edits_leave() {
        let temp = Temp::new();
        let store = &temp.0;
        temp.write(
            "todo.md",
            "- [ ] One id:1\n- [ ] Two id:2 [notes](context/2-gone.md)\n- [ ] Copy id:1\n- [ ] Three id:3 [notes](context/3-three.md)\n",
        );
        temp.write("done.md", "- [x] Also one id:1\n");
        temp.write("context/1-one.md", "for one of three tasks");
        temp.write("context/2-renamed.md", "renamed by hand");
        temp.write("context/3-three.md", "linked");
        temp.write("context/3-extra.md", "a second file for a task that has notes");
        temp.write("context/loose.md", "no id in the name");

        let snapshot = store.load().unwrap();
        let issues = store.check(&snapshot).unwrap();
        let two = snapshot.find(2).unwrap().clone();
        assert_eq!(issues.len(), 6);
        assert!(matches!(&issues[0], Issue::SharedId { id: 1, tasks } if tasks.len() == 3));
        assert_eq!(issues[1], Issue::MissingNotes { task: two.clone() });
        // Three tasks share id 1, so the file named for it has no single owner.
        assert_eq!(issues[2], Issue::OrphanNotes { path: "context/1-one.md".into(), suggested: None });
        // Task 2's link is broken, so the renamed file is offered to it.
        assert_eq!(issues[3], Issue::OrphanNotes { path: "context/2-renamed.md".into(), suggested: Some(two) });
        // Task 3 has its notes, so the extra file is offered to nobody.
        assert_eq!(issues[4], Issue::OrphanNotes { path: "context/3-extra.md".into(), suggested: None });
        assert_eq!(issues[5], Issue::OrphanNotes { path: "context/loose.md".into(), suggested: None });
        assert!(issues.iter().all(|issue| !issue.describe().is_empty()));

        let done = store.fix().unwrap();
        assert_eq!(done.len(), 3, "{done:?}");
        assert_eq!(
            temp.read("todo.md"),
            "- [ ] One id:1\n- [ ] Two id:2 [notes](context/2-renamed.md)\n- [ ] Copy id:4\n- [ ] Three id:3 [notes](context/3-three.md)\n"
        );
        assert_eq!(temp.read("done.md"), "- [x] Also one id:5\n");

        // With one owner left for id 1, its file can now be linked.
        let done = store.fix().unwrap();
        assert_eq!(done, ["Linked context/1-one.md to task 1."]);
        let left = store.check(&store.load().unwrap()).unwrap();
        assert_eq!(left.len(), 2);
        assert_eq!(store.fix().unwrap(), Vec::<String>::new());

        // The rest is a person's call: set a file aside, where the check no longer looks.
        assert_eq!(store.archive_notes("context/loose.md").unwrap(), "context/archive/loose.md");
        temp.write("context/loose.md", "another");
        assert_eq!(store.archive_notes("context/loose.md").unwrap(), "context/archive/loose-2.md");
        assert_eq!(temp.read("context/archive/loose.md"), "no id in the name");
        assert_eq!(store.check(&store.load().unwrap()).unwrap().len(), 1);
        assert!(store.archive_notes("context/loose.md").is_err());
        assert!(store.archive_notes("../outside.md").is_err());
    }

    #[test]
    fn a_broken_link_can_be_removed() {
        let temp = Temp::new();
        let store = &temp.0;
        temp.write("todo.md", "- [ ] One id:1 [notes](context/1-gone.md)\n");
        let snapshot = store.load().unwrap();
        let task = snapshot.list(List::Todo)[0].task_ref();
        let snapshot = store.unlink_notes(&task).unwrap();
        assert_eq!(temp.read("todo.md"), "- [ ] One id:1\n");
        assert_eq!(store.check(&snapshot).unwrap(), []);
    }
}
