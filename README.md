# md-todo

A todo list that lives in plain markdown files. You can use it three ways, and they all work
on the same files at the same time:

- A fast native window, built in Rust with [cpui](https://cpui.io).
- A command line tool called `todo`, made for scripts and AI agents.
- Any text editor.

![The Todo window with a list of tasks](docs/screenshots/todo.png)

## The folder

Everything is in `~/_todos`:

```text
~/_todos/
  todo.md       open tasks
  done.md       completed tasks
  archive.md    tasks you put away
  context/      one notes file per task that has notes
  AGENTS.md     how the folder works, written for agents
```

A task is one line:

```markdown
- [ ] Renew passport #personal P1 due:2026-12-22 created:2026-12-01 id:42 [notes](context/42-renew-passport.md)
```

- `#tag` is a tag. A task can have many.
- `P0` to `P3` is the priority. `P0` is the most urgent.
- `due:YYYY-MM-DD` is the due date.
- `id:42` is the task's id. The app assigns it. It never changes.
- `[notes](...)` links to a markdown file with the task's notes.

To use another folder, pass `--dir PATH` or set `MD_TODO_DIR`.

## Build

You need Rust 1.89 or newer.

```bash
cargo build --release
```

That builds two programs in `target/release`: `md-todo` (the window) and `todo` (the tool).

To get a Mac app for the Dock:

```bash
scripts/bundle.sh
```

That builds `target/Todo.app`. Run `scripts/bundle.sh install` to also copy it to
`/Applications`.

To put `todo` on your PATH:

```bash
cargo install --path .
```

## The window

- Type in the top field and press Enter to add a task. Details go in the same line:
  `Book flights #travel P1 due:fri`.
- Tick a box to complete a task. Untick it in Done to reopen it.
- Double click a task, or press Enter, to edit it. The edit sheet has the notes.
- Hover a row for the edit and archive buttons. Right click for a menu.
- Click a due date to set it to today, tomorrow, or a week from today. It works on a task
  that already has a date, so an overdue task is two clicks from next week. The same
  choices are in the right click menu and in the edit sheet.
- Click a priority to change it. A task without one shows a Set button when you hover its
  row. The same choices are in the right click menu.
- Click a tag to show only the tasks with that tag. Click it again to show them all. The
  Tags menu lists every tag in the list, with a count.
- Hold ⌘ and click to select several tasks. Hold ⇧ and click to select every task in
  between. ⌘A selects the whole list. Then pick a priority or a due date on any of them,
  and it is set on all of them. The right click menu, ⌘D and ⌘⌫ work on all of them too.
  The tasks change together, in one write to the file.
- Click a column header to sort.
- The View menu is in the Mac menu bar. It has two views. Default is one list, the soonest
  due date first. By Priority puts the tasks under a heading for each priority, `P0` first
  and the tasks without a priority last. Inside a priority the soonest due date is on top
  and the tasks without a date are last. Everything works the same in both views.
- The View menu also sets the text size. ⌘+ makes it bigger, ⌘- smaller, and ⌘0 puts it
  back. It scales the whole window, so the rows grow with the text.
- The window remembers the view and the text size. They are kept in
  `~/Library/Application Support/md-todo/settings`, apart from your tasks.
- The Problems view shows up only when something is out of step, such as a notes file that
  no task links to. Each problem has a button that fixes it.

The window reloads when the files change. Edit `todo.md` in your editor, or let an agent run
`todo add`, and the window shows it within a moment.

The edit sheet. Notes are plain markdown, so you and your agents can both write in them.

![The edit sheet, open on a task with notes](docs/screenshots/edit.png)

The Problems view, after some careless hand edits.

![The Problems view with four problems and a fix button for each](docs/screenshots/problems.png)

Quick due dates, and one tag at a time.

| | |
| --- | --- |
| ![The menu of quick due dates, open on an overdue task](docs/screenshots/dates.png) | ![The list showing only the tasks tagged eng](docs/screenshots/tags.png) |

The priority menu, and the By Priority view.

| | |
| --- | --- |
| ![The menu of priorities, open on a task](docs/screenshots/priority.png) | ![The list grouped under a heading for each priority](docs/screenshots/by-priority.png) |

Several tasks selected with ⌘ clicks. The priority picked here is set on all three.

![Three tasks selected, with the menu of priorities open for all of them](docs/screenshots/several.png)

Done, and dark mode. The window follows your Mac's appearance.

| | |
| --- | --- |
| ![The Done list](docs/screenshots/done.png) | ![The Todo list in dark mode](docs/screenshots/dark.png) |

| Keys | What they do |
| --- | --- |
| ⌘N | New task |
| ⌘F | Search. `#work` matches a tag. |
| ↩ or ⌘E | Edit the selected task |
| ⌘↩ | Save the edit |
| ⌘ click | Add a task to the selection, or take it out |
| ⇧ click | Select every task from the last one clicked to this one |
| ⌘A | Select every task in the list |
| ⌘D | Complete or reopen the selected tasks |
| ⌘⌫ | Archive or unarchive the selected tasks |
| ⌘⌫ or ⌥⌫ in a text field | Delete the word before the cursor |
| ⌘1 to ⌘4 | Todo, Done, Archive, Problems |
| ⌘+, ⌘-, ⌘0 | Bigger text, smaller text, the default size |
| ⌘R | Read the files again |

## The `todo` tool

```text
todo                                  list open tasks
todo list all --json                  every task, as JSON
todo show 42                          one task with its notes
todo add "Book flights #travel P1 due:2027-01-10"
todo edit 42 --title "New title" --priority P0 --due fri --tag work --untag home
todo done 42
todo reopen 42
todo archive 42
todo unarchive 42
todo note 42 "Found a cheaper fare."  add a paragraph to the notes
todo check                            list problems
todo check --fix                      repair what is safe to repair
```

Add `--json` to `list`, `show`, `add`, and `check` for output a program can read.

## Working with agents

Point an agent at `~/_todos`. `AGENTS.md` in that folder tells it the format, the commands,
and the rules for editing by hand. The file is written once and never replaced, so you can
change it.

## How it keeps your tasks safe

- It reads before it writes. Every change reads the files fresh, finds its task again, and
  changes only that line. Nothing is written from an old copy in memory.
- It never writes over a newer save. Right before writing, it checks that the files are
  still what it read. If your editor saved in between, it makes the change again on top of
  your save.
- It swaps files in whole. A crash cannot leave half a file.
- A move between two files writes the file that gains the task first. A crash can leave a
  task in both files. It cannot leave it in neither.
- Lines it does not understand are kept exactly as they are.
- There is no delete. Archive is the way out. To delete a task for good, remove its line in
  an editor.

## Tests

```bash
cargo test
```

The tests cover the format, the store, and the window. The window tests draw real frames
in memory, send keys and clicks, and then read the files.

Set `MD_TODO_SHOTS` to a folder to save a picture of the window at each step:

```bash
MD_TODO_SHOTS=/tmp/shots cargo test --bin md-todo
```

To time the window with 10,000 tasks:

```bash
cargo test --release --bin md-todo ten_thousand -- --ignored --nocapture
```

The pictures in this README are drawn the same way. They are the real window, drawn in
memory on a folder of made up tasks, with a Mac window frame painted around it. To redraw
them after the window changes:

```bash
scripts/screenshots.sh
```

## The code

```text
src/model.rs            a task and its parts
src/format.rs           reading and writing task lines
src/store.rs            the folder on disk and every change to it
src/check.rs            finding and fixing problems
src/view.rs             sorting and search
src/agents.rs           the text of AGENTS.md
src/bin/todo.rs         the command line tool
src/bin/md-todo/        the window
scripts/bundle.sh       builds Todo.app
scripts/icon.py         draws the app icon
scripts/screenshots.sh  redraws the pictures in docs/screenshots
```

The library never touches the window code. The window and the tool are thin layers over it.
