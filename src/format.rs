//! Reads and writes the markdown. Text in, text out: no file access here.
//!
//! One task is one line:
//!
//! ```text
//! - [ ] Renew passport #personal P1 due:2026-12-22 created:2026-12-01 id:42 [notes](context/42-renew-passport.md)
//! ```
//!
//! The details sit at the end of the line. The title is everything before them. Reading
//! starts at the end and stops at the first word that is not a detail, so
//! `Review P1 incidents #work P0` keeps `P1` in its title.

use std::fmt::Write;

use chrono::Datelike;

use crate::model::{Date, Priority, Task, clean_tag, is_tag};

const DATE_FORMAT: &str = "%Y-%m-%d";

/// Reads `YYYY-MM-DD`.
pub fn parse_date(text: &str) -> Option<Date> {
    (text.len() == 10)
        .then(|| Date::parse_from_str(text, DATE_FORMAT).ok())
        .flatten()
}

/// Reads a date a person typed: `YYYY-MM-DD`, `today`, `tomorrow`, a weekday such as `fri`,
/// or a step such as `+3d` or `+2w`. A weekday means its next occurrence after today.
pub fn resolve_date(text: &str, today: Date) -> Option<Date> {
    if let Some(date) = parse_date(text) {
        return Some(date);
    }
    let text = text.to_ascii_lowercase();
    let days = |n: u64| today.checked_add_days(chrono::Days::new(n));
    match text.as_str() {
        "today" => return Some(today),
        "tomorrow" => return days(1),
        _ => {}
    }
    if let Some(step) = text.strip_prefix('+') {
        let (count, unit) = step.split_at(step.len().saturating_sub(1));
        let count: u64 = count.parse().ok().filter(|_| count.bytes().all(|b| b.is_ascii_digit()))?;
        return match unit {
            "d" => days(count),
            "w" => days(count.checked_mul(7)?),
            _ => None,
        };
    }
    let weekday = match text.as_str() {
        "mon" | "monday" => 0,
        "tue" | "tues" | "tuesday" => 1,
        "wed" | "wednesday" => 2,
        "thu" | "thur" | "thurs" | "thursday" => 3,
        "fri" | "friday" => 4,
        "sat" | "saturday" => 5,
        "sun" | "sunday" => 6,
        _ => return None,
    };
    let now = u64::from(today.weekday().num_days_from_monday());
    let ahead = (weekday + 7 - now) % 7;
    days(if ahead == 0 { 7 } else { ahead })
}

/// One detail at the end of a task line.
enum Detail {
    Tag(String),
    Priority(Priority),
    Due(Date),
    Created(Date),
    Done(Date),
    Archived(Date),
    Id(u32),
    Notes(String),
}

fn parse_detail(token: &str, due: &dyn Fn(&str) -> Option<Date>) -> Option<Detail> {
    if let Some(tag) = token.strip_prefix('#') {
        return is_tag(tag).then(|| Detail::Tag(tag.to_string()));
    }
    if let Some(priority) = Priority::parse(token) {
        return Some(Detail::Priority(priority));
    }
    if let Some(path) = token.strip_prefix("[notes](").and_then(|t| t.strip_suffix(')')) {
        return is_notes_path(path).then(|| Detail::Notes(path.to_string()));
    }
    let (key, value) = token.split_once(':')?;
    match key {
        "due" => due(value).map(Detail::Due),
        "created" => parse_date(value).map(Detail::Created),
        "done" => parse_date(value).map(Detail::Done),
        "archived" => parse_date(value).map(Detail::Archived),
        "id" => (!value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()))
            .then(|| value.parse().ok())
            .flatten()
            .map(Detail::Id),
        _ => None,
    }
}

/// Whether `path` can sit in a notes link: one word, with no brackets to end the link early.
pub fn is_notes_path(path: &str) -> bool {
    !path.is_empty() && !path.contains(|c: char| c.is_whitespace() || matches!(c, '(' | ')'))
}

/// Reads a title followed by details. When a detail is written twice, the last one counts.
fn parse_with(text: &str, due: &dyn Fn(&str) -> Option<Date>) -> Task {
    let mut task = Task::default();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let start = rest
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8());
        let Some(detail) = parse_detail(&rest[start..], due) else {
            break;
        };
        // Reading runs backwards, so the first value seen for a field is the last one written.
        match detail {
            Detail::Tag(tag) => task.tags.push(tag),
            Detail::Priority(p) => task.priority = task.priority.or(Some(p)),
            Detail::Due(d) => task.due = task.due.or(Some(d)),
            Detail::Created(d) => task.created = task.created.or(Some(d)),
            Detail::Done(d) => task.done_on = task.done_on.or(Some(d)),
            Detail::Archived(d) => task.archived_on = task.archived_on.or(Some(d)),
            Detail::Id(id) => task.id = task.id.or(Some(id)),
            Detail::Notes(path) => task.notes = task.notes.or(Some(path)),
        }
        rest = rest[..start].trim_end();
    }
    task.title = rest.to_string();
    task.tags.reverse();
    let mut seen = Vec::with_capacity(task.tags.len());
    task.tags.retain(|tag| {
        let new = !seen.contains(tag);
        if new {
            seen.push(tag.clone());
        }
        new
    });
    task
}

/// Reads the text after a checkbox: a title, then details.
pub fn parse_text(text: &str) -> Task {
    parse_with(text, &parse_date)
}

/// Reads what a person typed to add a task, such as `Book flights #travel P1 due:fri`.
///
/// Only tags, a priority and a due date are taken from it. An id, a notes link or other dates
/// at the end are dropped: those belong to the app.
pub fn parse_entry(text: &str, today: Date) -> Task {
    let flat: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let typed = parse_with(&flat, &|value| resolve_date(value, today));
    Task {
        title: typed.title,
        tags: typed.tags,
        priority: typed.priority,
        due: typed.due,
        ..Task::default()
    }
}

/// Makes a task safe to write as one line that reads back the same.
///
/// The title becomes one line. Details typed at its end move into their fields, where they
/// replace the priority and due date and add to the tags. Tags are cleaned and listed once.
pub fn sanitize(task: &mut Task, today: Date) {
    let typed = parse_entry(&task.title, today);
    task.title = typed.title;
    task.priority = typed.priority.or(task.priority);
    task.due = typed.due.or(task.due);
    let mut tags: Vec<String> = Vec::with_capacity(task.tags.len() + typed.tags.len());
    for tag in task.tags.iter().chain(&typed.tags) {
        if let Some(tag) = clean_tag(tag)
            && !tags.contains(&tag)
        {
            tags.push(tag);
        }
    }
    task.tags = tags;
    if task.notes.as_deref().is_some_and(|path| !is_notes_path(path)) {
        task.notes = None;
    }
}

/// Reads one line. `None` when it is not a task: only a checkbox item that starts at the left
/// edge is one. An indented checkbox belongs to the task above it.
pub fn parse_task_line(line: &str) -> Option<Task> {
    let line = line.trim_end_matches(['\r', '\n']);
    let rest = ["- ", "* ", "+ "].iter().find_map(|bullet| line.strip_prefix(bullet))?;
    let rest = rest.trim_start();
    let (done, rest) = match rest.strip_prefix("[ ]") {
        Some(rest) => (false, rest),
        None => (true, rest.strip_prefix("[x]").or_else(|| rest.strip_prefix("[X]"))?),
    };
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let mut task = parse_text(rest);
    task.done = done;
    Some(task)
}

/// Writes a task as one line, details in a fixed order.
pub fn format_task(task: &Task) -> String {
    let mut line = String::with_capacity(task.title.len() + 96);
    line.push_str(if task.done { "- [x]" } else { "- [ ]" });
    if !task.title.is_empty() {
        line.push(' ');
        line.push_str(&task.title);
    }
    // Writing to a String cannot fail.
    for tag in &task.tags {
        let _ = write!(line, " #{tag}");
    }
    if let Some(priority) = task.priority {
        let _ = write!(line, " {priority}");
    }
    let dates = [
        ("due", task.due),
        ("created", task.created),
        ("done", task.done_on),
        ("archived", task.archived_on),
    ];
    for (key, date) in dates {
        if let Some(date) = date {
            let _ = write!(line, " {key}:{}", date.format(DATE_FORMAT));
        }
    }
    if let Some(id) = task.id {
        let _ = write!(line, " id:{id}");
    }
    if let Some(path) = &task.notes {
        let _ = write!(line, " [notes]({path})");
    }
    line
}

/// A task as it sits in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskEntry {
    /// The line exactly as read. Kept so that a task nobody changed is written back unchanged.
    pub raw: String,
    pub task: Task,
    /// Indented lines under the task. They move with it.
    pub body: Vec<String>,
}

impl TaskEntry {
    pub fn new(task: Task) -> TaskEntry {
        TaskEntry {
            raw: format_task(&task),
            task,
            body: Vec::new(),
        }
    }

    /// Replaces the task and rewrites its line. A Windows line ending is kept.
    pub fn set(&mut self, task: Task) {
        let ending = if self.raw.ends_with('\r') { "\r" } else { "" };
        self.raw = format_task(&task) + ending;
        self.task = task;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Task(TaskEntry),
    /// Any other line: a heading, a blank line, a note. Kept as is.
    Other(String),
}

/// One file, as a list of tasks and the lines between them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Doc {
    pub entries: Vec<Entry>,
    ends_with_newline: bool,
}

fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

fn is_indented(line: &str) -> bool {
    line.starts_with([' ', '\t']) && !is_blank(line)
}

impl Doc {
    /// Reads a whole file. Never fails: a line that is not a task is kept as it is.
    pub fn parse(text: &str) -> Doc {
        let mut lines: Vec<&str> = text.split('\n').collect();
        let ends_with_newline = text.ends_with('\n');
        // "a\n" splits into "a" and "", and "" into one empty piece: neither is a line.
        if ends_with_newline || text.is_empty() {
            lines.pop();
        }
        let mut entries = Vec::with_capacity(lines.len());
        let mut i = 0;
        while i < lines.len() {
            let Some(task) = parse_task_line(lines[i]) else {
                entries.push(Entry::Other(lines[i].to_string()));
                i += 1;
                continue;
            };
            // The body is the indented lines that follow, and the blank lines between them.
            let mut end = i + 1;
            loop {
                let next = (end..lines.len()).find(|&j| !is_blank(lines[j]));
                match next {
                    Some(j) if is_indented(lines[j]) => end = j + 1,
                    _ => break,
                }
            }
            entries.push(Entry::Task(TaskEntry {
                raw: lines[i].to_string(),
                task,
                body: lines[i + 1..end].iter().map(|line| line.to_string()).collect(),
            }));
            i = end;
        }
        Doc {
            entries,
            ends_with_newline,
        }
    }

    /// Writes the file back. Unchanged lines come out byte for byte as they went in.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        let mut first = true;
        let mut push = |line: &str| {
            if !first {
                text.push('\n');
            }
            first = false;
            text.push_str(line);
        };
        for entry in &self.entries {
            match entry {
                Entry::Other(line) => push(line),
                Entry::Task(entry) => {
                    push(&entry.raw);
                    entry.body.iter().for_each(|line| push(line));
                }
            }
        }
        if self.ends_with_newline && !self.entries.is_empty() {
            text.push('\n');
        }
        text
    }

    /// The tasks, each with its position in `entries`.
    pub fn tasks(&self) -> impl Iterator<Item = (usize, &TaskEntry)> {
        self.entries.iter().enumerate().filter_map(|(i, entry)| match entry {
            Entry::Task(task) => Some((i, task)),
            Entry::Other(_) => None,
        })
    }

    pub fn task(&self, index: usize) -> Option<&TaskEntry> {
        match self.entries.get(index) {
            Some(Entry::Task(task)) => Some(task),
            _ => None,
        }
    }

    pub fn task_mut(&mut self, index: usize) -> Option<&mut TaskEntry> {
        match self.entries.get_mut(index) {
            Some(Entry::Task(task)) => Some(task),
            _ => None,
        }
    }

    /// Adds a task after the last line that is not blank, and returns its position. A blank
    /// line under a heading stays between the heading and the task.
    pub fn push(&mut self, entry: TaskEntry) -> usize {
        let blank = |entry: &Entry| matches!(entry, Entry::Other(line) if is_blank(line));
        let last = self.entries.iter().rposition(|entry| !blank(entry));
        let mut at = last.map_or(0, |last| last + 1);
        let under_text = last.is_some_and(|last| matches!(self.entries[last], Entry::Other(_)));
        if under_text && self.entries.get(at).is_some_and(blank) {
            at += 1;
        }
        self.entries.insert(at, Entry::Task(entry));
        self.ends_with_newline = true;
        at
    }

    /// Takes a task out, with its body.
    pub fn remove(&mut self, index: usize) -> Option<TaskEntry> {
        match self.entries.get(index) {
            Some(Entry::Task(_)) => match self.entries.remove(index) {
                Entry::Task(task) => Some(task),
                Entry::Other(_) => None,
            },
            _ => None,
        }
    }

    /// The 1-based line number of the entry at `index`.
    pub fn line_number(&self, index: usize) -> usize {
        1 + self.entries[..index.min(self.entries.len())]
            .iter()
            .map(|entry| match entry {
                Entry::Task(task) => 1 + task.body.len(),
                Entry::Other(_) => 1,
            })
            .sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> Date {
        parse_date(text).unwrap()
    }

    #[test]
    fn reads_a_full_line() {
        let line = "- [ ] Renew passport #personal #errands P1 due:2026-12-22 created:2026-12-01 id:42 [notes](context/42-renew-passport.md)";
        let task = parse_task_line(line).unwrap();
        assert!(!task.done);
        assert_eq!(task.title, "Renew passport");
        assert_eq!(task.tags, ["personal", "errands"]);
        assert_eq!(task.priority, Some(Priority::P1));
        assert_eq!(task.due, Some(date("2026-12-22")));
        assert_eq!(task.created, Some(date("2026-12-01")));
        assert_eq!(task.id, Some(42));
        assert_eq!(task.notes.as_deref(), Some("context/42-renew-passport.md"));
        assert_eq!(format_task(&task), line);
    }

    #[test]
    fn details_count_only_at_the_end() {
        let task = parse_task_line("- [ ] Review P1 incidents #work P0").unwrap();
        assert_eq!(task.title, "Review P1 incidents");
        assert_eq!(task.priority, Some(Priority::P0));
        assert_eq!(task.tags, ["work"]);

        let task = parse_task_line("- [ ] Call #mom about the trip").unwrap();
        assert_eq!(task.title, "Call #mom about the trip");
        assert!(task.tags.is_empty());
    }

    #[test]
    fn words_that_only_look_like_details_stay_in_the_title() {
        for title in ["Fix bug #123", "Ship due:someday", "Ask about id:abc", "Use P4", "Mail a:b", "Pay due:2026-02-30"] {
            let task = parse_task_line(&format!("- [ ] {title}")).unwrap();
            assert_eq!(task.title, title);
            assert_eq!(task, Task { title: title.to_string(), ..Task::default() });
        }
    }

    #[test]
    fn the_last_of_a_repeated_detail_counts() {
        let task = parse_task_line("- [x] Plan P3 due:2026-01-01 #a #b #a P0 due:2026-05-05 id:1 id:9").unwrap();
        assert_eq!(task.title, "Plan");
        assert!(task.done);
        assert_eq!(task.priority, Some(Priority::P0));
        assert_eq!(task.due, Some(date("2026-05-05")));
        assert_eq!(task.id, Some(9));
        assert_eq!(task.tags, ["a", "b"]);
    }

    #[test]
    fn only_top_level_checkboxes_are_tasks() {
        for line in ["", "# Todo", "- plain item", "  - [ ] indented", "-[ ] no space", "- [ ]no space", "- [y] odd", "1. [ ] numbered", "Some text"] {
            assert_eq!(parse_task_line(line), None, "{line:?}");
        }
        for line in ["- [ ]", "- [ ] a", "* [x] a", "+ [X] a", "-  [ ] a", "- [ ] a\r"] {
            assert!(parse_task_line(line).is_some(), "{line:?}");
        }
        assert_eq!(parse_task_line("- [ ] a\r").unwrap().title, "a");
    }

    #[test]
    fn typed_dates_resolve_from_today() {
        let monday = date("2026-12-28");
        assert_eq!(resolve_date("today", monday), Some(monday));
        assert_eq!(resolve_date("tomorrow", monday), Some(date("2026-12-29")));
        assert_eq!(resolve_date("fri", monday), Some(date("2027-01-01")));
        assert_eq!(resolve_date("Monday", monday), Some(date("2027-01-04")));
        assert_eq!(resolve_date("+3d", monday), Some(date("2026-12-31")));
        assert_eq!(resolve_date("+2w", monday), Some(date("2027-01-11")));
        assert_eq!(resolve_date("2027-03-01", monday), Some(date("2027-03-01")));
        for bad in ["", "+", "+d", "+3", "+3x", "soon", "+-3d", "2027-3-1"] {
            assert_eq!(resolve_date(bad, monday), None, "{bad:?}");
        }
    }

    #[test]
    fn typed_text_gives_only_what_a_person_sets() {
        let today = date("2026-12-28");
        let task = parse_entry("Book flights #travel p1 due:tomorrow id:7 created:2020-01-01", today);
        assert_eq!(task.title, "Book flights");
        assert_eq!(task.tags, ["travel"]);
        assert_eq!(task.priority, Some(Priority::P1));
        assert_eq!(task.due, Some(date("2026-12-29")));
        assert_eq!((task.id, task.created), (None, None));
    }

    #[test]
    fn sanitize_moves_typed_details_out_of_the_title() {
        let today = date("2026-12-28");
        let mut task = Task {
            title: "Call\nmom  P0 #family".into(),
            tags: vec!["#home".into(), "two words".into(), "home".into(), "123".into()],
            priority: Some(Priority::P2),
            ..Task::default()
        };
        sanitize(&mut task, today);
        assert_eq!(task.title, "Call mom");
        assert_eq!(task.priority, Some(Priority::P0));
        assert_eq!(task.tags, ["home", "two-words", "family"]);
        assert_eq!(parse_task_line(&format_task(&task)).unwrap(), task);
    }

    /// A small generator, so the tests need no extra crate and always run the same cases.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.0 >> 33
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }

        fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
            items[self.below(items.len() as u64) as usize]
        }

        fn date(&mut self) -> Option<Date> {
            (self.below(2) == 0).then(|| {
                Date::from_ymd_opt(2020 + self.below(10) as i32, 1 + self.below(12) as u32, 1 + self.below(28) as u32)
                    .unwrap()
            })
        }
    }

    const WORDS: &[&str] = &[
        "Fix", "the", "P1", "#tag", "due:2026-01-01", "id:5", "report", "naïve", "日本語", "a:b", "[notes](x.md)",
        "#123", "P9", "(draft)", "-", "[x]", "due:soon", "  ", "\t", "created:2026-01-01", "done", "émoji🙂",
    ];

    #[test]
    fn any_cleaned_task_reads_back_as_written() {
        let today = date("2026-12-28");
        let mut rng = Rng(7);
        for _ in 0..5000 {
            let words = rng.below(6);
            let title: Vec<&str> = (0..words).map(|_| rng.pick(WORDS)).collect();
            let tags: Vec<String> = (0..rng.below(4))
                .map(|_| rng.pick(&["work", "home", "q4", "a/b", "x-y_z", "#bad tag", "123"]).to_string())
                .collect();
            let mut task = Task {
                done: rng.below(2) == 0,
                title: title.join(" "),
                tags,
                priority: Priority::ALL.get(rng.below(5) as usize).copied(),
                due: rng.date(),
                created: rng.date(),
                done_on: rng.date(),
                archived_on: rng.date(),
                id: (rng.below(2) == 0).then(|| rng.below(100_000) as u32),
                notes: (rng.below(3) == 0).then(|| format!("context/{}-note.md", rng.below(999))),
            };
            sanitize(&mut task, today);
            let line = format_task(&task);
            assert!(!line.contains('\n'), "{line:?}");
            assert_eq!(parse_task_line(&line).as_ref(), Some(&task), "{line:?}");
            // Writing what was read changes nothing.
            assert_eq!(format_task(&parse_task_line(&line).unwrap()), line);
        }
    }

    #[test]
    fn any_file_is_written_back_byte_for_byte() {
        let pieces = [
            "# Todo", "", "- [ ] One #a P1", "- [x] Two due:2026-01-01 id:3", "  a note under it", "\t- [ ] a subtask",
            "plain text", "   ", "- not a task", "* [ ] star", "- [ ] spaced   out    title   #x", "- [ ] cr\r", "\r",
            "- [ ] P1 P2 P3", "> quote", "```", "- [ ] dup id:1 id:2",
        ];
        let mut rng = Rng(11);
        for _ in 0..3000 {
            let count = rng.below(12);
            let mut text: String = (0..count).map(|_| rng.pick(&pieces)).collect::<Vec<_>>().join("\n");
            if rng.below(2) == 0 {
                text.push('\n');
            }
            assert_eq!(Doc::parse(&text).to_text(), text, "{text:?}");
        }
        for text in ["", "\n", "\n\n", "a", "a\n", "\na", "- [ ] a\n\n  b\n\nc\n"] {
            assert_eq!(Doc::parse(text).to_text(), text, "{text:?}");
        }
    }

    #[test]
    fn indented_lines_belong_to_the_task_above() {
        let text = "# Todo\n\n- [ ] One\n  detail\n\n  more detail\n  - [ ] subtask\n\n- [ ] Two\nloose line\n  not a body\n";
        let doc = Doc::parse(text);
        let tasks: Vec<_> = doc.tasks().map(|(_, entry)| entry).collect();
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].body, ["  detail", "", "  more detail", "  - [ ] subtask"]);
        assert!(tasks[1].body.is_empty());
        assert_eq!(doc.to_text(), text);
        let (two, _) = doc.tasks().nth(1).unwrap();
        assert_eq!(doc.line_number(two), 9);
    }

    #[test]
    fn a_new_task_goes_after_the_last_real_line() {
        let mut doc = Doc::parse("# Todo\n\n- [ ] One\n\n\n");
        doc.push(TaskEntry::new(Task { title: "Two".into(), ..Task::default() }));
        assert_eq!(doc.to_text(), "# Todo\n\n- [ ] One\n- [ ] Two\n\n\n");

        let mut doc = Doc::parse("");
        doc.push(TaskEntry::new(Task { title: "First".into(), ..Task::default() }));
        assert_eq!(doc.to_text(), "- [ ] First\n");

        let mut doc = Doc::parse("# Todo\n\n");
        doc.push(TaskEntry::new(Task { title: "First".into(), ..Task::default() }));
        assert_eq!(doc.to_text(), "# Todo\n\n- [ ] First\n");

        let mut doc = Doc::parse("- [ ] Windows\r\n");
        let (index, _) = doc.tasks().next().unwrap();
        let task = Task { title: "Changed".into(), ..Task::default() };
        doc.task_mut(index).unwrap().set(task);
        assert_eq!(doc.to_text(), "- [ ] Changed\r\n");

        let mut doc = Doc::parse("- [ ] One");
        doc.push(TaskEntry::new(Task { title: "Two".into(), ..Task::default() }));
        assert_eq!(doc.to_text(), "- [ ] One\n- [ ] Two\n");
    }

    #[test]
    fn removing_a_task_takes_its_body() {
        let mut doc = Doc::parse("- [ ] One\n  note\n- [ ] Two\n");
        let (first, _) = doc.tasks().next().unwrap();
        let taken = doc.remove(first).unwrap();
        assert_eq!(taken.body, ["  note"]);
        assert_eq!(doc.to_text(), "- [ ] Two\n");
        assert_eq!(doc.remove(5), None);
    }
}
