//! The `todo` command line tool: the same lists and the same changes as the window, for
//! scripts and agents.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use md_todo::format::resolve_date;
use md_todo::view::default_order;
use md_todo::{Date, Error, Issue, Item, List, Patch, Priority, Snapshot, Store, Task, TaskRef, store};
use serde_json::{Value, json};

#[derive(Parser)]
#[command(
    name = "todo",
    version,
    about = "Tasks kept as plain markdown.",
    long_about = "Tasks kept as plain markdown in a folder: todo.md, done.md, archive.md, and one \
                  notes file per task in context/.\n\nThe folder is ~/_todos, or $MD_TODO_DIR when \
                  set, or the path given with --dir. AGENTS.md in the folder explains the format."
)]
struct Cli {
    /// The todo folder to use
    #[arg(long, global = true, value_name = "PATH")]
    dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Which {
    Todo,
    Done,
    Archive,
    All,
}

#[derive(Subcommand)]
enum Command {
    /// List tasks. With no list named, the open tasks
    List {
        #[arg(value_enum, default_value = "todo")]
        which: Which,
        /// Only tasks with this tag
        #[arg(long, value_name = "TAG")]
        tag: Option<String>,
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
    /// Show one task with its notes
    Show {
        id: u32,
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
    /// Add a task, such as: todo add "Book flights #travel P1 due:fri"
    Add {
        /// The title, then any of: #tags, P0 to P3, due:DATE
        #[arg(required = true)]
        text: Vec<String>,
        /// Notes to start the task with
        #[arg(long, value_name = "TEXT")]
        notes: Option<String>,
        /// Print the new task as JSON
        #[arg(long)]
        json: bool,
    },
    /// Change a task. Only the fields named are changed
    Edit {
        id: u32,
        #[arg(long, value_name = "TEXT")]
        title: Option<String>,
        /// Add a tag. Can be given more than once
        #[arg(long, value_name = "TAG")]
        tag: Vec<String>,
        /// Remove a tag. Can be given more than once
        #[arg(long, value_name = "TAG")]
        untag: Vec<String>,
        /// P0 to P3, or none
        #[arg(long, value_name = "PRIORITY")]
        priority: Option<String>,
        /// YYYY-MM-DD, today, tomorrow, a weekday, +3d, +2w, or none
        #[arg(long, value_name = "DATE")]
        due: Option<String>,
    },
    /// Mark tasks complete
    Done {
        #[arg(required = true)]
        ids: Vec<u32>,
    },
    /// Mark tasks incomplete
    Reopen {
        #[arg(required = true)]
        ids: Vec<u32>,
    },
    /// Move tasks to the archive
    Archive {
        #[arg(required = true)]
        ids: Vec<u32>,
    },
    /// Move tasks out of the archive
    Unarchive {
        #[arg(required = true)]
        ids: Vec<u32>,
    },
    /// Add a paragraph to the end of a task's notes
    Note {
        id: u32,
        #[arg(required = true)]
        text: Vec<String>,
    },
    /// Look for notes files no task links to, broken links, and ids used twice
    Check {
        /// Repair what is safe to repair
        #[arg(long)]
        fix: bool,
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
    /// Point a task at a notes file that is already in the folder
    Link {
        id: u32,
        /// The file, relative to the todo folder, such as context/42-renew-passport.md
        path: String,
    },
    /// Remove the notes link from a task. The notes file stays
    Unlink { id: u32 },
    /// Print the todo folder
    Path,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("todo: {e}");
            ExitCode::FAILURE
        }
    }
}

fn invalid<T>(why: impl Into<String>) -> Result<T, Error> {
    Err(Error::Invalid(why.into()))
}

fn run(cli: Cli) -> Result<(), Error> {
    let store = Store::open(cli.dir.unwrap_or_else(store::default_dir))?;
    let command = cli.command.unwrap_or(Command::List {
        which: Which::Todo,
        tag: None,
        json: false,
    });
    match command {
        Command::List { which, tag, json } => list(&store, which, tag.as_deref(), json),
        Command::Show { id, json } => show(&store, id, json),
        Command::Add { text, notes, json } => add(&store, &text.join(" "), notes.as_deref(), json),
        Command::Edit {
            id,
            title,
            tag,
            untag,
            priority,
            due,
        } => {
            let priority = match priority.as_deref() {
                None => None,
                Some("none") => Some(None),
                Some(text) => match Priority::parse(text) {
                    Some(priority) => Some(Some(priority)),
                    None => return invalid(format!("`{text}` is not a priority. Use P0, P1, P2, P3 or none.")),
                },
            };
            let due = match due.as_deref() {
                None => None,
                Some("none") => Some(None),
                Some(text) => Some(Some(date(text, store.today())?)),
            };
            let patch = Patch {
                title,
                tags: None,
                add_tags: tag,
                remove_tags: untag,
                priority,
                due,
            };
            if patch.is_empty() {
                return invalid("Nothing to change. Give one of --title, --tag, --untag, --priority, --due.");
            }
            let snapshot = store.update(&TaskRef::id(id), &patch)?;
            print_line(snapshot.find(id)?, store.today());
            Ok(())
        }
        Command::Done { ids } => each(&store, &ids, "Completed", Store::complete),
        Command::Reopen { ids } => each(&store, &ids, "Reopened", Store::reopen),
        Command::Archive { ids } => each(&store, &ids, "Archived", Store::archive),
        Command::Unarchive { ids } => each(&store, &ids, "Unarchived", Store::unarchive),
        Command::Note { id, text } => {
            let snapshot = store.append_note(&TaskRef::id(id), &text.join(" "))?;
            let link = snapshot.find(id)?.task.notes.clone().unwrap_or_default();
            println!("Added to {link}");
            Ok(())
        }
        Command::Check { fix, json } => check(&store, fix, json),
        Command::Link { id, path } => {
            store.link_notes(&TaskRef::id(id), &path)?;
            println!("Linked {path} to task {id}");
            Ok(())
        }
        Command::Unlink { id } => {
            store.unlink_notes(&TaskRef::id(id))?;
            println!("Removed the notes link from task {id}");
            Ok(())
        }
        Command::Path => {
            println!("{}", store.dir().display());
            Ok(())
        }
    }
}

fn date(text: &str, today: Date) -> Result<Date, Error> {
    resolve_date(text, today).ok_or_else(|| {
        Error::Invalid(format!(
            "`{text}` is not a date. Use YYYY-MM-DD, today, tomorrow, a weekday, +3d, +2w or none."
        ))
    })
}

/// Runs one change for each id, and goes on past a failure so that one bad id does not stop
/// the rest. Fails at the end if any did.
fn each(
    store: &Store,
    ids: &[u32],
    did: &str,
    change: impl Fn(&Store, &TaskRef) -> Result<Snapshot, Error>,
) -> Result<(), Error> {
    let mut failed = 0;
    for &id in ids {
        match change(store, &TaskRef::id(id)) {
            Ok(snapshot) => match snapshot.find(id) {
                Ok(item) => println!("{did} {id}: {} ({})", item.task.title, item.list),
                Err(e) => println!("{did} {id}: {e}"),
            },
            Err(e) => {
                eprintln!("todo: {e}");
                failed += 1;
            }
        }
    }
    match failed {
        0 => Ok(()),
        _ => invalid(format!("{failed} of {} tasks could not be changed.", ids.len())),
    }
}

fn sorted<'a>(snapshot: &'a Snapshot, which: Which, tag: Option<&str>) -> Vec<&'a Item> {
    let lists: &[List] = match which {
        Which::Todo => &[List::Todo],
        Which::Done => &[List::Done],
        Which::Archive => &[List::Archive],
        Which::All => &List::ALL,
    };
    let tag = tag.map(|tag| tag.trim_start_matches('#'));
    let mut items = Vec::new();
    for &list in lists {
        let mut shown: Vec<&Item> = (snapshot.list(list).iter())
            .filter(|item| tag.is_none_or(|tag| item.task.tags.iter().any(|t| t == tag)))
            .collect();
        shown.sort_by(|a, b| default_order(list, a, b));
        items.extend(shown);
    }
    items
}

fn list(store: &Store, which: Which, tag: Option<&str>, json: bool) -> Result<(), Error> {
    let snapshot = store.load()?;
    let items = sorted(&snapshot, which, tag);
    let today = store.today();
    if json {
        let tasks: Vec<Value> = items.iter().map(|item| to_json(item, today)).collect();
        println!("{}", pretty(&Value::Array(tasks)));
        return Ok(());
    }
    if items.is_empty() {
        println!("No tasks.");
        return Ok(());
    }
    let all = matches!(which, Which::All);
    let mut last = None;
    for item in items {
        if all && last != Some(item.list) {
            if last.is_some() {
                println!();
            }
            println!("{}", item.list.file_name());
            last = Some(item.list);
        }
        print_line(item, today);
    }
    Ok(())
}

/// One task on one line: id, priority, due date, title, tags.
fn print_line(item: &Item, today: Date) {
    let task = &item.task;
    let id = task.id.map_or_else(|| "-".to_string(), |id| id.to_string());
    let priority = task.priority.map_or("  ", Priority::as_str);
    let due = match task.due {
        Some(due) if task.overdue(today) => format!("{due} late"),
        Some(due) => due.to_string(),
        None => String::new(),
    };
    let mut line = format!("{id:>5}  {priority}  {due:<15}  {}", task.title);
    for tag in &task.tags {
        line.push_str(&format!(" #{tag}"));
    }
    if task.notes.is_some() {
        line.push_str("  [notes]");
    }
    println!("{}", line.trim_end());
}

fn to_json(item: &Item, today: Date) -> Value {
    let task = &item.task;
    let date = |date: Option<Date>| date.map(|date| date.to_string());
    json!({
        "id": task.id,
        "list": item.list.name(),
        "title": task.title,
        "done": task.done,
        "tags": task.tags,
        "priority": task.priority.map(Priority::as_str),
        "due": date(task.due),
        "overdue": task.overdue(today),
        "created": date(task.created),
        "done_on": date(task.done_on),
        "archived_on": date(task.archived_on),
        "notes": task.notes,
        "file": item.list.file_name(),
        "line": item.line,
    })
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

fn show(store: &Store, id: u32, json: bool) -> Result<(), Error> {
    let snapshot = store.load()?;
    let item = snapshot.find(id)?;
    let task = &item.task;
    // Notes that cannot be read are reported, and the task is still shown.
    let (notes, problem) = match store.notes(task) {
        Ok(notes) => (notes, None),
        Err(e) => (String::new(), Some(e.to_string())),
    };
    if json {
        let mut value = to_json(item, store.today());
        value["notes_text"] = json!(notes);
        value["notes_file"] =
            json!(task.notes.as_deref().and_then(|link| store.notes_path(link)).map(|path| path.display().to_string()));
        if let Some(problem) = &problem {
            value["notes_problem"] = json!(problem);
        }
        println!("{}", pretty(&value));
        return Ok(());
    }
    println!("{}", task.title);
    println!("  id        {id}");
    println!("  list      {} ({}:{})", item.list, item.list.file_name(), item.line);
    println!("  status    {}", if task.done { "complete" } else { "open" });
    if let Some(priority) = task.priority {
        println!("  priority  {priority}");
    }
    if let Some(due) = task.due {
        println!("  due       {due}{}", if task.overdue(store.today()) { " (late)" } else { "" });
    }
    if !task.tags.is_empty() {
        let tags: Vec<String> = task.tags.iter().map(|tag| format!("#{tag}")).collect();
        println!("  tags      {}", tags.join(" "));
    }
    let dates = [("created", task.created), ("done", task.done_on), ("archived", task.archived_on)];
    for (name, date) in dates {
        if let Some(date) = date {
            println!("  {name:<9} {date}");
        }
    }
    if let Some(link) = &task.notes {
        println!("  notes     {link}");
    }
    if let Some(problem) = problem {
        println!("\n{problem}");
    } else if !notes.trim().is_empty() {
        println!("\n{}", notes.trim_end());
    }
    Ok(())
}

fn add(store: &Store, text: &str, notes: Option<&str>, json: bool) -> Result<(), Error> {
    let task = Task {
        title: text.to_string(),
        ..Task::default()
    };
    let (id, mut snapshot) = store.add(task)?;
    if let Some(notes) = notes.filter(|notes| !notes.trim().is_empty()) {
        snapshot = store.set_notes(&TaskRef::id(id), &format!("{}\n", notes.trim_end()))?;
    }
    let item = snapshot.find(id)?;
    if json {
        println!("{}", pretty(&to_json(item, store.today())));
    } else {
        println!("Added {id}: {}", item.task.title);
    }
    Ok(())
}

fn check(store: &Store, fix: bool, json: bool) -> Result<(), Error> {
    let fixed = if fix { store.fix()? } else { Vec::new() };
    let snapshot = store.load()?;
    let issues = store.check(&snapshot)?;
    if json {
        let issues: Vec<Value> = issues.iter().map(|issue| issue_json(issue, store)).collect();
        println!("{}", pretty(&json!({ "fixed": fixed, "issues": issues })));
        return Ok(());
    }
    for line in &fixed {
        println!("Fixed: {line}");
    }
    if issues.is_empty() {
        println!("No problems found.");
        return Ok(());
    }
    println!("{} to look at:", if issues.len() == 1 { "1 problem".to_string() } else { format!("{} problems", issues.len()) });
    for issue in &issues {
        println!("- {}", issue.describe());
        println!("  {}", advice(issue));
    }
    Ok(())
}

/// What to do about an issue, as a command where there is one.
fn advice(issue: &Issue) -> String {
    match issue {
        Issue::OrphanNotes { path, suggested: Some(task) } => match task.task.id {
            Some(id) => format!("To link it: todo link {id} {path}"),
            None => "Run `todo check --fix` to link it.".to_string(),
        },
        Issue::OrphanNotes { path, .. } => {
            format!("To link it to a task: todo link ID {path}. Or move the file to context/archive/.")
        }
        Issue::MissingNotes { task } => match task.task.id {
            Some(id) => format!("To remove the link: todo unlink {id}. Or put the file back."),
            None => "Remove the link from the line, or put the file back.".to_string(),
        },
        Issue::SharedId { .. } => "Run `todo check --fix` to give all but the first a new id.".to_string(),
    }
}

fn issue_json(issue: &Issue, store: &Store) -> Value {
    let today = store.today();
    let mut value = match issue {
        Issue::OrphanNotes { path, suggested } => json!({
            "kind": "orphan_notes",
            "path": path,
            "suggested_task": suggested.as_ref().map(|item| to_json(item, today)),
        }),
        Issue::MissingNotes { task } => json!({
            "kind": "missing_notes",
            "task": to_json(task, today),
        }),
        Issue::SharedId { id, tasks } => json!({
            "kind": "shared_id",
            "id": id,
            "tasks": tasks.iter().map(|item| to_json(item, today)).collect::<Vec<_>>(),
        }),
    };
    value["message"] = json!(issue.describe());
    value["advice"] = json!(advice(issue));
    value
}
