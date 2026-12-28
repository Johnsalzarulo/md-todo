//! The guide written into a new todo folder, for agents and people who edit it by hand.

/// The text of `AGENTS.md`. It is written once and never replaced, so the owner can edit it.
pub const AGENTS_MD: &str = r#"# How this folder works

This folder is a todo list kept as plain markdown. A person edits it by hand, an app edits it,
and agents like you edit it. Follow these rules so nothing gets lost.

## The files

- `todo.md`: open tasks.
- `done.md`: completed tasks.
- `archive.md`: tasks that were put away. They can be open or complete.
- `context/`: one notes file for each task that has notes.

## A task is one line

```markdown
- [ ] Renew passport #personal P1 due:2026-12-22 created:2026-12-01 id:42 [notes](context/42-renew-passport.md)
```

The title comes first. The details come last. A detail in the middle of a title is only part
of the title.

- `#tag`: a tag. A task can have many.
- `P0` to `P3`: the priority. `P0` is the most urgent. No priority is fine.
- `due:YYYY-MM-DD`: the due date.
- `created:`, `done:`, `archived:`: dates the app sets.
- `id:N`: the task's id. It never changes. Never reuse one and never make one up.
- `[notes](context/...)`: a link to the task's notes file.

Indented lines under a task belong to it and move with it. Every other line, such as a
heading or a blank line, is left alone.

## Reading

Read `todo.md` for what is open. Follow a task's `[notes]` link for its details.

If you can run commands, these give you the same thing in a strict shape:

```text
todo list --json          open tasks
todo list all --json      every task, with the list each one is in
todo show 42              one task with its notes
todo show 42 --json
```

## Changing things with the tool

Use the `todo` tool when you can run commands. It is the safest way to change anything.

```text
todo add "Book flights #travel P1 due:2027-01-10"
todo edit 42 --title "New title" --priority P0 --due 2027-01-15 --tag work --untag home
todo edit 42 --priority none --due none
todo done 42
todo reopen 42
todo archive 42
todo unarchive 42
todo note 42 "Found a cheaper fare on the 9th."
todo check
```

`todo add` prints the new id. A due date can also be `today`, `tomorrow`, a weekday such as
`fri`, or a step such as `+3d` or `+2w`. `todo note` adds a paragraph to the end of the task's
notes and creates the notes file if there is none.

## Changing things by editing the files

This works too. The app tidies up the next time it reads the folder.

- Add a task: add a line at the end of `todo.md`, such as `- [ ] Title #tag P1 due:2027-01-10`.
  Leave out `id:`. The app gives the task one.
- Complete a task: tick its box. Change `[ ]` to `[x]`. The app moves the line to `done.md`.
- Reopen a task: untick its box in `done.md`. The app moves the line back to `todo.md`.
- Change a task: edit its line. Keep its `id:` and its `[notes]` link.
- Archive a task: move its line, and any indented lines under it, to the end of `archive.md`.
- Add notes: write in the file the task links to. If the task has no link, create
  `context/<id>-<short-name>.md` and add `[notes](context/<id>-<short-name>.md)` to the end of
  the task's line.

Rules for editing by hand:

- Read the file again right before you write it. Someone else may have changed it.
- Save the whole file in one step. Do not write it in pieces.
- Change only the lines you mean to change. Leave the rest exactly as it is.
- Do not delete a task unless the owner asked you to. Archive it instead.
- Do not rename or move a notes file.

## Notes files

A notes file is plain markdown. Add to the end of it. Do not rewrite what is already there.
Put a heading with the date and your name over what you add, so the owner can tell who wrote
what:

```markdown
## 2026-12-28, research agent

Found a cheaper fare on the 9th.
```

## Check your work

Run `todo check` after editing files by hand. It lists notes files that no task links to,
links to files that are missing, and ids used by more than one task. `todo check --fix`
repairs what it safely can.
"#;
