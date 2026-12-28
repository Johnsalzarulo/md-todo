//! The task type. No file access and no UI code here.

use std::fmt;

/// A calendar day, written `YYYY-MM-DD`.
pub type Date = chrono::NaiveDate;

/// Today in the local time zone.
pub fn today() -> Date {
    chrono::Local::now().date_naive()
}

/// `P0` is the most urgent, `P3` the least.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    P0,
    P1,
    P2,
    P3,
}

impl Priority {
    pub const ALL: [Priority; 4] = [Priority::P0, Priority::P1, Priority::P2, Priority::P3];

    /// Reads `P0` to `P3`, in either case.
    pub fn parse(text: &str) -> Option<Priority> {
        match text {
            "P0" | "p0" => Some(Priority::P0),
            "P1" | "p1" => Some(Priority::P1),
            "P2" | "p2" => Some(Priority::P2),
            "P3" | "p3" => Some(Priority::P3),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Priority::P0 => "P0",
            Priority::P1 => "P1",
            Priority::P2 => "P2",
            Priority::P3 => "P3",
        }
    }
}

impl fmt::Display for Priority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One of the three files a task can live in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum List {
    Todo,
    Done,
    Archive,
}

impl List {
    pub const ALL: [List; 3] = [List::Todo, List::Done, List::Archive];

    pub fn file_name(self) -> &'static str {
        match self {
            List::Todo => "todo.md",
            List::Done => "done.md",
            List::Archive => "archive.md",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            List::Todo => "todo",
            List::Done => "done",
            List::Archive => "archive",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

impl fmt::Display for List {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// One task, as read from one line of markdown.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Task {
    /// The checkbox: `[x]` or `[ ]`.
    pub done: bool,
    pub title: String,
    /// Without the leading `#`.
    pub tags: Vec<String>,
    pub priority: Option<Priority>,
    pub due: Option<Date>,
    pub created: Option<Date>,
    /// The day it was marked complete.
    pub done_on: Option<Date>,
    /// The day it was archived.
    pub archived_on: Option<Date>,
    pub id: Option<u32>,
    /// Path of the notes file, relative to the todo folder.
    pub notes: Option<String>,
}

impl Task {
    /// True when the task is not complete and its due date has passed.
    pub fn overdue(&self, today: Date) -> bool {
        !self.done && self.due.is_some_and(|due| due < today)
    }
}

/// Makes `text` a valid tag, or returns `None` when nothing usable is left.
///
/// A tag holds letters, digits, `-`, `_` and `/`, and at least one letter. A tag of digits
/// only would turn "Fix bug #123" into a tag.
pub fn clean_tag(text: &str) -> Option<String> {
    let tag: String = text
        .trim()
        .trim_start_matches('#')
        .chars()
        .map(|c| if c.is_whitespace() { '-' } else { c })
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '/'))
        .collect();
    is_tag(&tag).then_some(tag)
}

/// Whether `tag`, without its `#`, is a valid tag as written.
pub fn is_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '/'))
        && tag.chars().any(char::is_alphabetic)
}
