//! The window: three lists, a quick add field, an edit dialog, and a view of problems.
//!
//! The window keeps a copy of the files in memory to draw from, and never writes from that
//! copy. Every change goes through the store, which reads the files fresh, and hands back
//! what is now on disk.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{Datelike, Days};
use cpui::{
    Align, App, CursorIcon, IconName, Key, Response, Shortcut, Sort, SortDirection, TableColumn, ToastPosition, Ui,
};
use md_todo::model::clean_tag;
use md_todo::view::{default_order, has_tag, matches, none_last, same_tag, tag_counts};
use md_todo::{Date, Issue, Item, List, Patch, Priority, Snapshot, Store, Task, TaskRef};

const EDIT_DIALOG: &str = "edit";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Todo,
    Done,
    Archive,
    Problems,
}

impl View {
    fn list(self) -> Option<List> {
        match self {
            View::Todo => Some(List::Todo),
            View::Done => Some(List::Done),
            View::Archive => Some(List::Archive),
            View::Problems => None,
        }
    }
}

/// How a list is laid out. The window calls this the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    /// One list, in the list's own order.
    #[default]
    Default,
    /// The tasks of each priority under a heading, the most urgent priority first.
    ByPriority,
}

impl Layout {
    const ALL: [Layout; 2] = [Layout::Default, Layout::ByPriority];

    fn label(self) -> &'static str {
        match self {
            Layout::Default => "Default",
            Layout::ByPriority => "By priority",
        }
    }

    /// The name in the settings file.
    pub fn name(self) -> &'static str {
        match self {
            Layout::Default => "default",
            Layout::ByPriority => "priority",
        }
    }

    pub fn named(name: &str) -> Option<Layout> {
        Layout::ALL.into_iter().find(|layout| layout.name() == name)
    }
}

/// The text sizes, as how much the whole window is scaled. Command with + and - step through
/// them.
pub const TEXT_SIZES: [f32; 8] = [0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

/// The text size the window starts with.
pub const TEXT_SIZE: f32 = 1.0;

/// A change of the text size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextStep {
    Bigger,
    Smaller,
    Default,
}

/// A row of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    /// A task, as a position in the current list.
    Task(usize),
    /// The heading over the tasks of one priority, with how many there are.
    Group(Option<Priority>, usize),
}

impl Row {
    fn task(self) -> Option<usize> {
        match self {
            Row::Task(index) => Some(index),
            Row::Group(..) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    QuickAdd,
    Search,
}

/// The edit dialog's fields, kept apart from the task until Save.
struct Edit {
    /// The task as it was when the dialog opened. Save writes only the fields that differ
    /// from it, so a change made elsewhere to another field is kept.
    target: Item,
    title: String,
    tags: String,
    priority: Option<Priority>,
    due: Option<cpui::Date>,
    notes: String,
    notes_before: String,
    /// Why the notes cannot be shown, when they cannot.
    notes_problem: Option<String>,
    /// Save was pressed with an empty title.
    title_missing: bool,
}

/// Something the user asked for this frame. Collected while the interface is declared and
/// run after it, when nothing borrows the lists any more.
enum Action {
    Add,
    Complete(TaskRef),
    Reopen(TaskRef),
    Archive(TaskRef),
    Unarchive(TaskRef),
    Edit(Item),
    Save,
    /// Sets the due date, or clears it.
    SetDue(TaskRef, Option<Date>),
    SetPriority(TaskRef, Option<Priority>),
    SetLayout(Layout),
    TextSize(TextStep),
    /// Shows only the tasks with this tag, or all of them again when it is already the one
    /// shown. `None` shows all.
    FilterTag(Option<String>),
    OpenNotes(String),
    OpenFolder,
    LinkNotes(TaskRef, String),
    UnlinkNotes(TaskRef),
    SetAsideNotes(String),
    Renumber(TaskRef),
}

pub struct TodoApp {
    store: Store,
    /// The folder as the footer shows it, with the home folder written as `~`.
    folder: String,
    snapshot: Snapshot,
    issues: Vec<Issue>,
    view: View,
    layout: Layout,
    /// One of [`TEXT_SIZES`].
    text_size: f32,
    /// The file the layout and the text size are kept in between runs, if any.
    settings: Option<PathBuf>,
    /// The rows shown: the tasks searched, then sorted, with a heading over each group when
    /// the layout has groups.
    rows: Vec<Row>,
    selected: Option<usize>,
    /// The id of the selected task, so that the selection follows it when the rows change.
    selected_id: Option<u32>,
    sort: Option<Sort>,
    quick_add: String,
    search: String,
    /// The tag the lists are narrowed to, without its `#`.
    tag: Option<String>,
    /// The task whose date menu is open, as a position in the current list. Its date cell
    /// keeps its look while the pointer is on the menu.
    date_menu: Option<usize>,
    /// The same for the menu of priorities.
    priority_menu: Option<usize>,
    /// Whether a menu of the window was open when it was last drawn. A row under a menu is
    /// not under the pointer.
    menu_open: bool,
    /// The same for the frame being drawn, gathered as its menus are declared.
    menu_seen: bool,
    /// Command or Option with Backspace was pressed in a text field this frame, and no field
    /// has acted on it yet.
    delete_word: bool,
    edit: Option<Edit>,
    /// A message to show once, and whether it is an error.
    message: Option<(String, bool)>,
    focus: Option<Focus>,
    /// Whether a text field of the window had the keyboard in the last frame.
    typing: bool,
    /// Set by the watcher thread when a file changed on disk.
    changed: Arc<AtomicBool>,
    watching: bool,
    today: Date,
}

impl TodoApp {
    pub fn new(store: Store) -> TodoApp {
        let folder = store.dir().display().to_string();
        let home = std::env::home_dir().map(|home| home.display().to_string());
        let folder = match home.as_deref().and_then(|home| folder.strip_prefix(home)) {
            Some(rest) => format!("~{rest}"),
            None => folder,
        };
        let mut app = TodoApp {
            today: store.today(),
            folder,
            store,
            snapshot: Snapshot::default(),
            issues: Vec::new(),
            view: View::Todo,
            layout: Layout::Default,
            text_size: TEXT_SIZE,
            settings: None,
            rows: Vec::new(),
            selected: None,
            selected_id: None,
            sort: None,
            quick_add: String::new(),
            search: String::new(),
            tag: None,
            date_menu: None,
            priority_menu: None,
            menu_open: false,
            menu_seen: false,
            delete_word: false,
            edit: None,
            message: None,
            focus: Some(Focus::QuickAdd),
            typing: false,
            changed: Arc::new(AtomicBool::new(false)),
            watching: false,
        };
        app.reload();
        app
    }

    /// Keeps the layout and the text size in `file` between runs, and starts with the ones
    /// saved there.
    pub fn remember_in(mut self, file: Option<PathBuf>) -> TodoApp {
        if let Some(file) = &file {
            let saved = crate::settings::read(file);
            (self.layout, self.text_size) = (saved.layout, saved.text_size);
            self.refresh_rows();
        }
        self.settings = file;
        self
    }

    /// How much the whole window is scaled, text and all.
    pub fn text_size(&self) -> f32 {
        self.text_size
    }

    /// Makes the text a step bigger or smaller, or the size it starts with, and remembers it
    /// for the next run. The window takes the new size when it is next drawn.
    pub fn step_text_size(&mut self, step: TextStep) {
        let now = TEXT_SIZES.iter().position(|&size| size >= self.text_size).unwrap_or(TEXT_SIZES.len() - 1);
        let size = match step {
            TextStep::Bigger => TEXT_SIZES[(now + 1).min(TEXT_SIZES.len() - 1)],
            TextStep::Smaller => TEXT_SIZES[now.saturating_sub(1)],
            TextStep::Default => TEXT_SIZE,
        };
        if size != self.text_size {
            self.text_size = size;
            self.save_settings();
        }
    }

    fn save_settings(&self) {
        if let Some(file) = &self.settings {
            let settings = crate::settings::Settings {
                layout: self.layout,
                text_size: self.text_size,
            };
            // The window works the same if this fails. It only starts as it did before.
            let _ = crate::settings::write(file, settings);
        }
    }

    /// Never starts the thread that watches the files. For tests, which reload by hand.
    #[cfg(test)]
    pub fn without_watcher(mut self) -> TodoApp {
        self.watching = true;
        self
    }

    /// Shows another folder name in the footer. For pictures, which are drawn on a
    /// throwaway folder.
    #[cfg(test)]
    pub fn show_folder_as(&mut self, folder: &str) {
        self.folder = folder.to_string();
    }

    /// The titles of the tasks shown, from the top.
    #[cfg(test)]
    pub fn shown(&self) -> Vec<&str> {
        let Some(list) = self.view.list() else {
            return Vec::new();
        };
        let items = self.snapshot.list(list);
        self.rows.iter().filter_map(|row| row.task()).map(|i| items[i].task.title.as_str()).collect()
    }

    /// The headings shown, from the top, each with its count.
    #[cfg(test)]
    pub fn headings(&self) -> Vec<String> {
        let headings = self.rows.iter().filter_map(|row| match row {
            Row::Group(priority, count) => Some(format!("{} {count}", group_title(*priority))),
            Row::Task(_) => None,
        });
        headings.collect()
    }

    /// The title of the selected task.
    #[cfg(test)]
    pub fn selected_title(&self) -> Option<&str> {
        self.selected_item().map(|item| item.task.title.as_str())
    }

    /// What the quick add field, the search field, and the title field of the edit sheet hold.
    #[cfg(test)]
    pub fn typed(&self) -> (&str, &str, Option<&str>) {
        (&self.quick_add, &self.search, self.edit.as_ref().map(|edit| edit.title.as_str()))
    }

    /// Says that the files changed, as the watcher thread does.
    #[cfg(test)]
    pub fn files_changed(&self) {
        self.changed.store(true, Ordering::Relaxed);
    }

    pub fn set_view(&mut self, view: View) {
        self.view = view;
        self.selected = None;
        self.selected_id = None;
        self.sort = None;
        self.refresh_rows();
    }

    /// Lays the lists out another way, and remembers it for the next run.
    pub fn set_layout(&mut self, layout: Layout) {
        let changed = self.layout != layout;
        self.layout = layout;
        // A layout comes in its own order. A sort picked on a column heading is dropped.
        self.sort = None;
        self.refresh_rows();
        if changed {
            self.save_settings();
        }
    }

    /// Reads the files again.
    fn reload(&mut self) {
        // For checking by hand that a change on disk reaches a real window.
        if std::env::var_os("MD_TODO_TRACE").is_some() {
            eprintln!("md-todo: reading the files again");
        }
        match self.store.load() {
            Ok(snapshot) => self.set_snapshot(snapshot),
            Err(e) => self.message = Some((e.to_string(), true)),
        }
    }

    fn set_snapshot(&mut self, snapshot: Snapshot) {
        self.snapshot = snapshot;
        self.today = self.store.today();
        self.issues = match self.store.check(&self.snapshot) {
            Ok(issues) => issues,
            Err(e) => {
                self.message = Some((e.to_string(), true));
                Vec::new()
            }
        };
        if self.view == View::Problems && self.issues.is_empty() {
            self.view = View::Todo;
        }
        self.refresh_rows();
    }

    /// Works out which tasks to show, and in what order.
    fn refresh_rows(&mut self) {
        let Some(list) = self.view.list() else {
            self.rows.clear();
            self.selected = None;
            return;
        };
        let items = self.snapshot.list(list);
        let (query, tag) = (self.search.trim(), self.tag.as_deref());
        let shown = |item: &Item| {
            tag.is_none_or(|tag| has_tag(item, tag)) && (query.is_empty() || matches(item, query))
        };
        let mut tasks: Vec<usize> = (0..items.len()).filter(|&i| shown(&items[i])).collect();
        let by_default = |a: &usize, b: &usize| default_order(list, &items[*a], &items[*b]);
        let by_priority = |a: &usize, b: &usize| none_last(items[*a].task.priority, items[*b].task.priority);
        match self.sort {
            None => tasks.sort_by(by_default),
            Some(sort) => {
                tasks.sort_by(by_default);
                // The sorts below are stable, so equal rows keep the default order.
                match sort.column {
                    COLUMN_TASK => tasks.sort_by_cached_key(|&i| items[i].task.title.to_lowercase()),
                    COLUMN_PRIORITY => tasks.sort_by(by_priority),
                    _ => tasks.sort_by(|&a, &b| none_last(date_shown(list, &items[a].task), date_shown(list, &items[b].task))),
                }
                if sort.direction == SortDirection::Descending {
                    tasks.reverse();
                }
            }
        }
        let mut rows: Vec<Row> = Vec::with_capacity(tasks.len() + 5);
        match self.layout {
            Layout::Default => rows.extend(tasks.into_iter().map(Row::Task)),
            Layout::ByPriority => {
                // Stable too: inside one priority the tasks keep the order they have above.
                tasks.sort_by(by_priority);
                for group in tasks.chunk_by(|&a, &b| items[a].task.priority == items[b].task.priority) {
                    rows.push(Row::Group(items[group[0]].task.priority, group.len()));
                    rows.extend(group.iter().copied().map(Row::Task));
                }
            }
        }
        // The selection follows its task. When the task left the list, the row that took its
        // place is selected, so that the keyboard can go on down the list.
        let place = |id| rows.iter().position(|row| row.task().is_some_and(|i| items[i].task.id == Some(id)));
        let followed = self.selected_id.and_then(place);
        let kept = self.selected.filter(|_| !rows.is_empty()).map(|row| row.min(rows.len() - 1));
        // A heading is never selected. The task under it is, and every heading has one.
        let kept = kept.map(|row| if rows[row].task().is_some() { row } else { row + 1 });
        self.selected = followed.or(kept);
        self.selected_id = self.selected.and_then(|row| rows[row].task()).and_then(|i| items[i].task.id);
        self.rows = rows;
    }

    fn selected_item(&self) -> Option<&Item> {
        let list = self.view.list()?;
        let index = self.rows.get(self.selected?)?.task()?;
        self.snapshot.list(list).get(index)
    }

    fn start_watching(&mut self, ui: &Ui<'_>) {
        if !self.watching {
            self.watching = true;
            crate::watch::start(self.store.clone(), self.snapshot.stamp.clone(), ui.waker(), self.changed.clone());
        }
    }

    /// Keyboard shortcuts for the whole window. They all hold Command, so typing never
    /// triggers one.
    fn shortcuts(&mut self, ui: &mut Ui<'_>, action: &mut Option<Action>) {
        let typing = std::mem::take(&mut self.typing);
        // In a text field, Command or Option with Backspace deletes the word before the caret.
        // The key is taken here, before the field sees it as a plain Backspace.
        let word_keys = [Shortcut::command(Key::Backspace), Shortcut::new(Key::Backspace).alt()];
        self.delete_word = typing && ui.input().shortcuts.iter().any(|shortcut| word_keys.contains(shortcut));
        if self.delete_word {
            ui.take_key(Key::Backspace);
        }
        // The text size, wherever the keyboard is. Command + is Command Shift = on the keyboard,
        // and the key is read without its Shift.
        let steps = [('=', TextStep::Bigger), ('+', TextStep::Bigger), ('-', TextStep::Smaller), ('0', TextStep::Default)];
        for (key, step) in steps {
            let plain = Shortcut::command(key);
            if ui.shortcut_pressed(plain) || ui.shortcut_pressed(plain.shift()) {
                self.step_text_size(step);
            }
        }
        if self.edit.is_some() {
            // Asked of the raw input: a focused button or select would otherwise keep the
            // Enter for itself. The key is taken so that the notes do not get a new line.
            if ui.input().shortcuts.contains(&Shortcut::command(Key::Enter)) {
                ui.take_key(Key::Enter);
                *action = Some(Action::Save);
            }
            return;
        }
        let views = [('1', View::Todo), ('2', View::Done), ('3', View::Archive), ('4', View::Problems)];
        for (key, view) in views {
            let shown = view != View::Problems || !self.issues.is_empty();
            if shown && ui.shortcut_pressed(Shortcut::command(key)) {
                self.set_view(view);
            }
        }
        if ui.shortcut_pressed(Shortcut::command('n')) {
            self.set_view(View::Todo);
            self.focus = Some(Focus::QuickAdd);
        }
        if ui.shortcut_pressed(Shortcut::command('f')) {
            self.focus = Some(Focus::Search);
        }
        if ui.shortcut_pressed(Shortcut::command('r')) {
            self.reload();
        }
        let Some(item) = self.selected_item() else {
            return;
        };
        if ui.shortcut_pressed(Shortcut::command('d')) {
            let task = item.task_ref();
            *action = Some(if item.task.done { Action::Reopen(task) } else { Action::Complete(task) });
        }
        if ui.shortcut_pressed(Shortcut::command('e')) {
            *action = Some(Action::Edit(item.clone()));
        }
        // In a text field, Command Backspace deletes a word. It must not also archive a task.
        if !typing && ui.shortcut_pressed(Shortcut::command(Key::Backspace)) {
            let task = item.task_ref();
            *action = Some(if item.list == List::Archive { Action::Unarchive(task) } else { Action::Archive(task) });
        }
    }

    fn toolbar(&mut self, ui: &mut Ui<'_>, action: &mut Option<Action>) {
        let counts = List::ALL.map(|list| self.snapshot.list(list).len());
        let problems = self.issues.len();
        let before = self.view;
        let mut searched = false;
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            ui.segmented(&mut self.view).aria_label("List").children(|group| {
                group.item(View::Todo, "Todo").badge(counts[0]);
                group.item(View::Done, "Done").badge(counts[1]);
                group.item(View::Archive, "Archive").badge(counts[2]);
                if problems > 0 {
                    group.item(View::Problems, "Problems").icon(IconName::Warning).badge(problems);
                }
            });
            ui.spacer();
            if let Some(list) = self.view.list() {
                let layout = self.layout;
                let button = ui.button("View").outline().icon_end(IconName::ChevronDown);
                let button = button.tooltip("Choose how the list is laid out").response();
                let text_size = self.text_size;
                let picked = ui.dropdown_menu(&button).align(Align::End).children(|ui| {
                    let mut picked = None;
                    for choice in Layout::ALL {
                        let item = ui.menu_item(choice.label()).when(choice == layout, |item| item.checked(true));
                        if item.clicked() {
                            picked = Some(Action::SetLayout(choice));
                        }
                    }
                    ui.menu_separator();
                    let step = ui.submenu("Text size").children(|ui| text_size_menu(ui, text_size));
                    picked.or(step.flatten().map(Action::TextSize))
                });
                self.menu_seen |= picked.is_some();
                if let Some(Some(picked)) = picked {
                    *action = Some(picked);
                }
                let tag = self.tag.as_deref();
                // Plain while it shows every tag, filled while it shows one.
                let button = match tag {
                    Some(tag) => ui.button(format_args!("#{tag}")),
                    None => ui.button("Tags").outline(),
                };
                let button = button.icon_end(IconName::ChevronDown).tooltip("Show the tasks with one tag").response();
                // The tags are counted only while the menu is open.
                let items = self.snapshot.list(list);
                let picked = ui.dropdown_menu(&button).align(Align::End).children(|ui| tag_menu(ui, items, tag));
                self.menu_seen |= picked.is_some();
                if let Some(Some(picked)) = picked {
                    *action = Some(Action::FilterTag(picked));
                }
                let clear = "Show every tag";
                if tag.is_some() && ui.button(clear).ghost().icon(IconName::Close).icon_only().tooltip(clear).clicked() {
                    *action = Some(Action::FilterTag(None));
                }
                let search = ui
                    .text_input(&mut self.search)
                    .placeholder("Search")
                    .icon(IconName::Search)
                    .clearable()
                    .w(240)
                    .response();
                searched = search.changed();
                self.typing |= search.focused();
                word_delete(ui, &search, &self.search, &mut self.delete_word);
                if self.focus == Some(Focus::Search) {
                    ui.focus(&search);
                    self.focus = None;
                }
            }
        });
        if self.view != before {
            self.set_view(self.view);
        } else if searched {
            self.refresh_rows();
        }
    }

    fn quick_add(&mut self, ui: &mut Ui<'_>, action: &mut Option<Action>) {
        if self.view != View::Todo {
            return;
        }
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            let input = ui
                .text_input(&mut self.quick_add)
                .placeholder("Add a task. Try: Book flights #travel P1 due:fri")
                .icon(IconName::Plus)
                .w_fill()
                .response();
            self.typing |= input.focused();
            word_delete(ui, &input, &self.quick_add, &mut self.delete_word);
            let empty = self.quick_add.trim().is_empty();
            let add = ui.button("Add").primary().disabled(empty).clicked();
            if (input.submitted() || add) && !empty {
                *action = Some(Action::Add);
            }
            if self.focus == Some(Focus::QuickAdd) {
                ui.focus(&input);
                self.focus = None;
            }
        });
    }

    fn table(&mut self, ui: &mut Ui<'_>, action: &mut Option<Action>) {
        let Some(list) = self.view.list() else {
            return;
        };
        let items = self.snapshot.list(list);
        let rows = &self.rows;
        if rows.is_empty() {
            let searched = !self.search.trim().is_empty();
            let (title, hint) = match (items.is_empty(), list, &self.tag) {
                (false, _, Some(tag)) if searched => {
                    ("No matches", format!("No task with the tag #{tag} matches the search."))
                }
                (false, _, Some(tag)) => ("No matches", format!("No task in this list has the tag #{tag}.")),
                (false, _, None) => ("No matches", "No task in this list matches the search.".to_string()),
                (true, List::Todo, _) => ("Nothing to do", "Type a task above and press Enter.".to_string()),
                (true, List::Done, _) => ("Nothing done yet", "Completed tasks show up here.".to_string()),
                (true, List::Archive, _) => ("The archive is empty", "Archived tasks show up here.".to_string()),
            };
            ui.column().fill().center().children(|ui| {
                ui.empty(title).description(hint);
            });
            return;
        }
        let theme = ui.theme();
        let today = self.today;
        let date_title = match list {
            List::Todo => "Due",
            List::Done => "Completed",
            List::Archive => "Archived",
        };
        // Grouped by priority, the list is always in that order. The heading sorts nothing.
        let priority = TableColumn::new("Priority").w(92);
        let priority = match self.layout {
            Layout::Default => priority.sortable(),
            Layout::ByPriority => priority,
        };
        let columns = [
            TableColumn::new("").w(34),
            TableColumn::new("Task").w_fill().sortable(),
            TableColumn::new("Tags").w(200),
            priority,
            TableColumn::new(date_title).w(116).sortable(),
            TableColumn::new("").w(72),
        ];
        let selected = self.selected;
        let filter = self.tag.as_deref();
        let (date_menu, priority_menu) = (self.date_menu, self.priority_menu);
        let (mut date_menu_now, mut priority_menu_now) = (None, None);
        // The pointer, unless the edit sheet or a menu covers the table.
        let pointer = ui.pointer().filter(|_| self.edit.is_none() && !self.menu_open);
        let table = ui
            .table(&columns, rows.len())
            .h_fill()
            .row_height(ROW_HEIGHT)
            .selected(&mut self.selected)
            .sort(&mut self.sort)
            .show(|row, i| {
                let index = match rows[i] {
                    Row::Task(index) => index,
                    Row::Group(priority, count) => {
                        row.cell(|ui| first_cell(ui, |_| {}));
                        row.cell(|ui| {
                            ui.row().gap(8).items_center().children(|ui| {
                                ui.text(group_title(priority)).font_semibold();
                                ui.text(count).text_sm().muted();
                            });
                        });
                        // A row has a cell for every column.
                        for _ in 2..columns.len() {
                            row.text("");
                        }
                        return;
                    }
                };
                let item = &items[index];
                let task = &item.task;
                // Asked of the row's place, not of its hover: the pointer over one of the
                // row's own buttons is still over the row.
                let place = row.response().rect();
                let active = selected == Some(i) || pointer.is_some_and(|(x, y)| place.contains(x, y));
                row.cell(|ui| {
                    first_cell(ui, |ui| {
                        let mut done = task.done;
                        let label = if done { "Mark incomplete" } else { "Mark complete" };
                        if ui.checkbox(&mut done, "").aria_label(label).changed() {
                            let task = item.task_ref();
                            *action = Some(if done { Action::Complete(task) } else { Action::Reopen(task) });
                        }
                    });
                });
                row.cell(|ui| {
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        let title = if task.title.is_empty() { "(no title)" } else { task.title.as_str() };
                        match task.done {
                            true => ui.text(title).truncate().muted(),
                            false => ui.text(title).truncate(),
                        };
                        if task.notes.is_some() || item.has_body {
                            ui.icon(IconName::FileText).size(14).text_color(theme.muted_foreground);
                        }
                    });
                });
                row.cell(|ui| {
                    ui.row().gap(4).children(|ui| {
                        for tag in &task.tags {
                            let on = filter.is_some_and(|filter| same_tag(filter, tag));
                            // Drawn as a badge, which itself takes no clicks. The tag shown
                            // now is in the accent color.
                            let (fill, text) = match on {
                                true => (theme.background.mix(theme.accent, 0.24), theme.accent),
                                false => (theme.muted, theme.foreground),
                            };
                            let chip = ui.row().px(8).py(2).rounded_full().bg(fill);
                            let chip = chip.hover(|style| style.bg(fill.mix(theme.foreground, 0.1)));
                            let (_, chip) = chip.children_with_response(|ui| {
                                ui.text(tag).text_sm().text_color(text);
                            });
                            if chip.hovered() {
                                ui.set_cursor(CursorIcon::Pointer);
                            }
                            match on {
                                true => ui.tooltip(&chip, "Show every tag"),
                                false => ui.tooltip(&chip, format_args!("Show only #{tag}")),
                            }
                            if chip.clicked() {
                                *action = Some(Action::FilterTag(Some(tag.clone())));
                            }
                        }
                    });
                });
                row.cell(|ui| {
                    // Only a task still to do has a priority worth changing from the list.
                    if list != List::Todo {
                        if let Some(priority) = task.priority {
                            priority_badge(ui, priority);
                        }
                        return;
                    }
                    let open = priority_menu == Some(index);
                    let button = cell_button(ui, |ui| match task.priority {
                        Some(priority) => priority_badge(ui, priority),
                        // A task without a priority shows the way to set one only on its own row.
                        None if active || open => {
                            ui.icon(IconName::Flag).size(14).text_color(theme.muted_foreground);
                            ui.text("Set").text_sm().muted();
                        }
                        None => {}
                    });
                    ui.tooltip(&button, "Set the priority");
                    let chosen = ui.dropdown_menu(&button).children(|ui| priority_choices(ui, task.priority));
                    if chosen.is_some() {
                        priority_menu_now = Some(index);
                    }
                    if let Some(Some(priority)) = chosen {
                        *action = Some(Action::SetPriority(item.task_ref(), priority));
                    }
                });
                match (list, date_shown(list, task)) {
                    // A due date is a button that opens the quick dates.
                    (List::Todo, due) => row.cell(|ui| {
                        let open = date_menu == Some(index);
                        let button = cell_button(ui, |ui| match due {
                            Some(date) if task.overdue(today) => {
                                ui.text(short_date(date, today)).text_color(theme.danger);
                            }
                            Some(date) => {
                                ui.text(short_date(date, today)).muted();
                            }
                            // A task without a date shows the way to set one only on its own row.
                            None if active || open => {
                                ui.icon(IconName::Calendar).size(14).text_color(theme.muted_foreground);
                                ui.text("Set").text_sm().muted();
                            }
                            None => {}
                        });
                        ui.tooltip(&button, "Set the due date");
                        let chosen = ui.dropdown_menu(&button).children(|ui| due_menu(ui, today, due));
                        if chosen.is_some() {
                            date_menu_now = Some(index);
                        }
                        match chosen.flatten() {
                            Some(DueChoice::Date(date)) => *action = Some(Action::SetDue(item.task_ref(), date)),
                            Some(DueChoice::Pick) => *action = Some(Action::Edit(item.clone())),
                            None => {}
                        }
                    }),
                    (_, Some(date)) => {
                        row.text(short_date(date, today)).muted();
                    }
                    (_, None) => {
                        row.text("");
                    }
                }
                row.cell(|ui| {
                    if !active {
                        return;
                    }
                    ui.row().gap(2).children(|ui| {
                        if ui.button("Edit").ghost().small().icon(IconName::Edit).icon_only().tooltip("Edit").clicked() {
                            *action = Some(Action::Edit(item.clone()));
                        }
                        let (label, icon) = match list {
                            List::Archive => ("Unarchive", IconName::Undo),
                            _ => ("Archive", IconName::Archive),
                        };
                        if ui.button(label).ghost().small().icon(icon).icon_only().tooltip(label).clicked() {
                            let task = item.task_ref();
                            *action = Some(match list {
                                List::Archive => Action::Unarchive(task),
                                _ => Action::Archive(task),
                            });
                        }
                    });
                });
            });

        let task_at = |row: usize| rows.get(row).and_then(|row| row.task()).map(|i| &items[i]);
        if let Some(item) = table.activated().and_then(task_at) {
            *action = Some(Action::Edit(item.clone()));
        }
        // A heading is never selected. A click on one, or a key that lands on one, selects the
        // task under it. A step up from that task goes on to the task over the heading.
        if let Some(row) = self.selected
            && task_at(row).is_none()
            && row + 1 < rows.len()
        {
            let up = row > 0 && selected == Some(row + 1);
            self.selected = Some(if up { row - 1 } else { row + 1 });
            ui.request_repaint();
        }
        // A right click selects its row first, so the menu is about the selected task.
        let chosen = self.selected.and_then(task_at);
        let menu = ui.context_menu(&table.response()).children(|ui| {
            let Some(item) = chosen else {
                return;
            };
            let task = item.task_ref();
            if ui.menu_item("Edit").icon(IconName::Edit).shortcut(Shortcut::command('e')).clicked() {
                *action = Some(Action::Edit(item.clone()));
            }
            let (label, toggled) = match item.task.done {
                true => ("Mark incomplete", Action::Reopen(task.clone())),
                false => ("Mark complete", Action::Complete(task.clone())),
            };
            if ui.menu_item(label).icon(IconName::Check).shortcut(Shortcut::command('d')).clicked() {
                *action = Some(toggled);
            }
            if list == List::Todo {
                let priority = ui.submenu("Priority").icon(IconName::Flag);
                if let Some(Some(priority)) = priority.children(|ui| priority_choices(ui, item.task.priority)) {
                    *action = Some(Action::SetPriority(task.clone(), priority));
                }
                let due = ui.submenu("Due").icon(IconName::Calendar);
                match due.children(|ui| due_menu(ui, today, item.task.due)).flatten() {
                    Some(DueChoice::Date(date)) => *action = Some(Action::SetDue(task.clone(), date)),
                    Some(DueChoice::Pick) => *action = Some(Action::Edit(item.clone())),
                    None => {}
                }
            }
            let (label, icon, moved) = match list {
                List::Archive => ("Unarchive", IconName::Undo, Action::Unarchive(task)),
                _ => ("Archive", IconName::Archive, Action::Archive(task)),
            };
            if ui.menu_item(label).icon(icon).shortcut(Shortcut::command(Key::Backspace)).clicked() {
                *action = Some(moved);
            }
            if let Some(link) = &item.task.notes {
                ui.menu_separator();
                if ui.menu_item("Open notes file").icon(IconName::ExternalLink).clicked() {
                    *action = Some(Action::OpenNotes(link.clone()));
                }
            }
        });

        self.menu_seen |= menu.is_some() || date_menu_now.is_some() || priority_menu_now.is_some();
        self.date_menu = date_menu_now;
        self.priority_menu = priority_menu_now;
        let sort_changed = table.sort_changed();
        if table.changed() {
            self.selected_id = self.selected.and_then(task_at).and_then(|item| item.task.id);
        }
        if sort_changed {
            self.refresh_rows();
        }
    }

    fn problems(&mut self, ui: &mut Ui<'_>, action: &mut Option<Action>) {
        let issues = &self.issues;
        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().gap(8).children(|ui| {
                ui.text("Things that hand edits left out of step. Nothing here is deleted.").muted();
                for (i, issue) in issues.iter().enumerate() {
                    ui.key(i, |ui| {
                        ui.card().w_fill().p(12).gap(8).children(|ui| problem(ui, issue, action));
                    });
                }
            });
        });
    }

    fn footer(&mut self, ui: &mut Ui<'_>, action: &mut Option<Action>) {
        ui.row().w_fill().gap(12).items_center().children(|ui| {
            if ui.button(&self.folder).link().small().tooltip("Open the folder").clicked() {
                *action = Some(Action::OpenFolder);
            }
            ui.spacer();
            let hint = match self.view {
                View::Problems => "",
                _ => "⌘N new   ⌘F search   ↩ edit   ⌘D done   ⌘⌫ archive",
            };
            ui.text(hint).text_sm().muted();
        });
    }

    fn edit_dialog(&mut self, ui: &mut Ui<'_>, action: &mut Option<Action>) {
        let today = self.today;
        // Kept apart from `self` while the sheet borrows the fields being edited.
        let (mut typing, mut delete_word) = (false, self.delete_word);
        let Some(edit) = &mut self.edit else {
            return;
        };
        let priorities = [
            (None, "None"),
            (Some(Priority::P0), "P0"),
            (Some(Priority::P1), "P1"),
            (Some(Priority::P2), "P2"),
            (Some(Priority::P3), "P3"),
        ];
        let (mut save, mut cancel) = (false, false);
        ui.sheet(EDIT_DIALOG).title("Edit task").size(460).children(|ui| {
            let title = ui.field("Title").when(edit.title_missing, |field| field.error("A task needs a title."));
            title.children(|ui| {
                let input = ui.text_input(&mut edit.title).autofocus().w_fill().response();
                save |= input.submitted();
                if input.changed() {
                    edit.title_missing = false;
                }
                typing |= input.focused();
                word_delete(ui, &input, &edit.title, &mut delete_word);
            });
            ui.field("Tags").children(|ui| {
                let input = ui.text_input(&mut edit.tags).placeholder("work travel").w_fill().response();
                save |= input.submitted();
                typing |= input.focused();
                word_delete(ui, &input, &edit.tags, &mut delete_word);
            });
            ui.row().w_fill().gap(12).items_start().children(|ui| {
                ui.field("Priority").children(|ui| {
                    ui.select(&mut edit.priority, &priorities).w(170);
                });
                ui.field("Due").children(|ui| {
                    ui.row().gap(6).items_center().children(|ui| {
                        ui.date_picker(&mut edit.due).placeholder("No date").w(150);
                        if edit.due.is_some() && ui.button("Clear").ghost().small().clicked() {
                            edit.due = None;
                        }
                    });
                    ui.row().gap(4).children(|ui| {
                        for (label, days) in QUICK_DATES {
                            if ui.button(label).outline().small().clicked() {
                                edit.due = to_picker(today + Days::new(days));
                            }
                        }
                    });
                });
            });
            match &edit.notes_problem {
                Some(problem) => {
                    ui.alert(problem).warning();
                    ui.spacer();
                }
                None => {
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.text("Notes").font_medium();
                        ui.spacer();
                        if let Some(link) = &edit.target.task.notes
                            && ui.button(link).link().small().tooltip("Open the notes file").clicked()
                        {
                            *action = Some(Action::OpenNotes(link.clone()));
                        }
                    });
                    let hint = "Markdown. Saved to its own file in context/.";
                    let input = ui.textarea(&mut edit.notes).placeholder(hint).mono().w_fill().h_fill().response();
                    typing |= input.focused();
                    word_delete(ui, &input, &edit.notes, &mut delete_word);
                }
            }
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.text("⌘↩ saves").text_sm().muted();
                ui.spacer();
                cancel = ui.button("Cancel").outline().clicked();
                save |= ui.button("Save").primary().clicked();
            });
        });
        self.typing |= typing;
        self.delete_word = delete_word;
        if save {
            *action = Some(Action::Save);
        } else if cancel || ui.dialog_dismissed(EDIT_DIALOG) || !ui.is_dialog_open(EDIT_DIALOG) {
            ui.close_dialog(EDIT_DIALOG);
            self.edit = None;
        }
    }

    fn open_edit(&mut self, item: Item, ui: &mut Ui<'_>) {
        let (notes, notes_problem) = match self.store.notes(&item.task) {
            Ok(notes) => (notes, None),
            Err(e) => (String::new(), Some(e.to_string())),
        };
        let task = &item.task;
        self.edit = Some(Edit {
            title: task.title.clone(),
            tags: task.tags.join(" "),
            priority: task.priority,
            due: task.due.and_then(to_picker),
            notes_before: notes.clone(),
            notes,
            notes_problem,
            title_missing: false,
            target: item,
        });
        ui.open_dialog(EDIT_DIALOG);
    }

    /// Writes what the sheet changed: first the fields of the task, then its notes.
    ///
    /// The sheet closes only when all of it is written. After an error it stays open, so
    /// what was typed can still be copied out.
    fn save_edit(&mut self, ui: &mut Ui<'_>) -> md_todo::store::Result<Option<Snapshot>> {
        let Some(edit) = &mut self.edit else {
            return Ok(None);
        };
        if edit.title.trim().is_empty() {
            edit.title_missing = true;
            return Ok(None);
        }
        let before = &edit.target.task;
        let mut tags: Vec<String> = Vec::new();
        for tag in edit.tags.split(|c: char| c.is_whitespace() || c == ',').filter_map(clean_tag) {
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        let after = Task {
            title: edit.title.trim().to_string(),
            tags,
            priority: edit.priority,
            due: edit.due.and_then(|date| Date::from_ymd_opt(date.year(), date.month().into(), date.day().into())),
            ..before.clone()
        };
        let task = edit.target.task_ref();
        let mut snapshot = None;
        let patch = Patch::between(before, &after);
        if !patch.is_empty() {
            snapshot = Some(self.store.update(&task, &patch)?);
        }
        if edit.notes_problem.is_none() && edit.notes != edit.notes_before {
            // The line may have just changed, so the task is found again by its id.
            let task = TaskRef { raw: None, ..task };
            snapshot = Some(self.store.set_notes(&task, &edit.notes)?);
        }
        ui.close_dialog(EDIT_DIALOG);
        self.edit = None;
        Ok(snapshot)
    }

    fn run(&mut self, action: Action, ui: &mut Ui<'_>) {
        let store = &self.store;
        let result = match action {
            Action::Edit(item) => {
                self.open_edit(item, ui);
                return;
            }
            Action::OpenNotes(link) => {
                match store.notes_path(&link).filter(|path| path.is_file()) {
                    Some(path) => open(&path),
                    None => self.message = Some((format!("There is no notes file at {link}."), true)),
                }
                return;
            }
            Action::OpenFolder => {
                open(store.dir());
                return;
            }
            Action::FilterTag(tag) => {
                // Asking for the tag already shown is asking to see every tag again.
                let shown = |tag: &String| self.tag.as_deref().is_some_and(|now| same_tag(now, tag));
                self.tag = tag.filter(|tag| !shown(tag));
                self.refresh_rows();
                return;
            }
            Action::Add => {
                let text = std::mem::take(&mut self.quick_add);
                let task = Task {
                    title: text.clone(),
                    ..Task::default()
                };
                match store.add(task) {
                    Ok((id, snapshot)) => {
                        self.selected_id = Some(id);
                        Ok(Some(snapshot))
                    }
                    Err(e) => {
                        // What was typed is put back, not lost.
                        self.quick_add = text;
                        Err(e)
                    }
                }
            }
            Action::Save => self.save_edit(ui),
            Action::SetDue(task, due) => {
                // The task may move in the list. The selection goes with it.
                self.selected_id = task.id.or(self.selected_id);
                let patch = Patch {
                    due: Some(due),
                    ..Patch::default()
                };
                store.update(&task, &patch).map(Some)
            }
            Action::SetLayout(layout) => {
                self.set_layout(layout);
                return;
            }
            Action::TextSize(step) => {
                self.step_text_size(step);
                return;
            }
            Action::SetPriority(task, priority) => {
                self.selected_id = task.id.or(self.selected_id);
                let patch = Patch {
                    priority: Some(priority),
                    ..Patch::default()
                };
                store.update(&task, &patch).map(Some)
            }
            Action::Complete(task) => store.complete(&task).map(Some),
            Action::Reopen(task) => store.reopen(&task).map(Some),
            Action::Archive(task) => store.archive(&task).map(Some),
            Action::Unarchive(task) => store.unarchive(&task).map(Some),
            Action::LinkNotes(task, link) => store.link_notes(&task, &link).map(Some),
            Action::UnlinkNotes(task) => store.unlink_notes(&task).map(Some),
            Action::Renumber(task) => store.renumber(&task).map(|(_, snapshot)| Some(snapshot)),
            Action::SetAsideNotes(link) => store.archive_notes(&link).map(|to| {
                self.message = Some((format!("Moved to {to}"), false));
                None
            }),
        };
        match result {
            Ok(Some(snapshot)) => self.set_snapshot(snapshot),
            Ok(None) => self.reload(),
            Err(e) => {
                // The files may not be what the window shows, so they are read again.
                self.reload();
                self.message = Some((e.to_string(), true));
            }
        }
    }
}

const COLUMN_TASK: usize = 1;
const COLUMN_PRIORITY: usize = 3;

/// The date a list shows in its date column.
fn date_shown(list: List, task: &Task) -> Option<Date> {
    match list {
        List::Todo => task.due,
        List::Done => task.done_on,
        List::Archive => task.archived_on,
    }
}

/// The height of a table row.
const ROW_HEIGHT: f32 = 36.0;

/// The first cell of a table row: what `content` draws, and a thin line under the whole row,
/// so the eye can follow one task across the columns.
fn first_cell<'a>(ui: &mut Ui<'a>, content: impl FnOnce(&mut Ui<'a>)) {
    let line = ui.theme().border;
    // As tall as the row, so that its bottom edge is the row's.
    ui.row().h(ROW_HEIGHT).items_center().children(|ui| {
        // From the row's left edge to past its right one, where the table cuts it off. Declared
        // first, so the cells are drawn over it.
        ui.row().absolute().left(-12).right(-10_000).bottom(0).h(1).bg(line).children(|_| {});
        content(ui);
    });
}

/// A table cell that is a button: what `content` draws, on a background while the pointer is
/// over it. Pulled left by its padding, so the content lines up with the column heading.
fn cell_button<'a>(ui: &mut Ui<'a>, content: impl FnOnce(&mut Ui<'a>)) -> Response {
    let theme = ui.theme();
    // Darker than a neutral badge and than a row under the pointer, so it shows over both.
    let fill = theme.muted.mix(theme.foreground, 0.1);
    let button = ui.row().h(24).px(6).gap(4).items_center().rounded_md().ml(-6);
    let (_, button) = button.hover(|style| style.bg(fill)).children_with_response(content);
    if button.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    button
}

/// The choices of the text size. Returns the one picked.
fn text_size_menu(ui: &mut Ui<'_>, size: f32) -> Option<TextStep> {
    let mut picked = None;
    let (smallest, biggest) = (TEXT_SIZES[0], TEXT_SIZES[TEXT_SIZES.len() - 1]);
    let choices = [
        ("Bigger", '+', TextStep::Bigger, size >= biggest),
        ("Smaller", '-', TextStep::Smaller, size <= smallest),
        ("Default size", '0', TextStep::Default, size == TEXT_SIZE),
    ];
    ui.menu_label(format_args!("{:.0}%", size * 100.0));
    for (label, key, step, off) in choices {
        if ui.menu_item(label).shortcut(Shortcut::command(key)).disabled(off).clicked() {
            picked = Some(step);
        }
    }
    picked
}

/// The heading over the tasks that have `priority`.
fn group_title(priority: Option<Priority>) -> &'static str {
    match priority {
        Some(priority) => priority.as_str(),
        None => "No priority",
    }
}

/// The badge of a priority. The two most urgent are in color.
fn priority_badge(ui: &mut Ui<'_>, priority: Priority) {
    match priority {
        Priority::P0 => ui.badge("P0").danger(),
        Priority::P1 => ui.badge("P1").warning(),
        priority => ui.badge(priority),
    };
}

/// The menu of priorities for a task that has `priority`. Returns the one picked: `Some(None)`
/// is no priority.
fn priority_choices(ui: &mut Ui<'_>, priority: Option<Priority>) -> Option<Option<Priority>> {
    let mut picked = None;
    for choice in Priority::ALL {
        // The priority the task has now is checked. Picking it again changes nothing.
        let item = ui.menu_item(choice).when(priority == Some(choice), |item| item.checked(true));
        if item.clicked() && priority != Some(choice) {
            picked = Some(Some(choice));
        }
    }
    if priority.is_some() {
        ui.menu_separator();
        if ui.menu_item("No priority").clicked() {
            picked = Some(None);
        }
    }
    picked
}

/// The due dates one click away, as days from today.
const QUICK_DATES: [(&str, u64); 3] = [("Today", 0), ("Tomorrow", 1), ("1 week", 7)];

/// What was picked in the menu of quick due dates.
enum DueChoice {
    /// This date, or no date.
    Date(Option<Date>),
    /// Any other date, picked in the edit sheet.
    Pick,
}

/// The menu of quick due dates for a task due on `due`. Returns what was picked.
fn due_menu(ui: &mut Ui<'_>, today: Date, due: Option<Date>) -> Option<DueChoice> {
    let mut choice = None;
    for (label, days) in QUICK_DATES {
        let date = today + Days::new(days);
        // The date the task has now is checked. Picking it again changes nothing.
        let item = ui.menu_item(label).when(due == Some(date), |item| item.checked(true));
        if item.clicked() && due != Some(date) {
            choice = Some(DueChoice::Date(Some(date)));
        }
    }
    ui.menu_separator();
    if ui.menu_item("Pick a date").clicked() {
        choice = Some(DueChoice::Pick);
    }
    if due.is_some() && ui.menu_item("No date").clicked() {
        choice = Some(DueChoice::Date(None));
    }
    choice
}

/// The menu of the tags in `items`, with the one shown now checked. Returns the tag picked:
/// `Some(None)` is every tag.
fn tag_menu(ui: &mut Ui<'_>, items: &[Item], shown: Option<&str>) -> Option<Option<String>> {
    let mut picked = None;
    if ui.menu_item("Every tag").when(shown.is_none(), |item| item.checked(true)).clicked() {
        picked = Some(None);
    }
    let mut tags = tag_counts(items);
    // The tag shown may be on no task of this list. It is listed anyway, so it can be turned off.
    if let Some(shown) = shown
        && !tags.iter().any(|(tag, _)| same_tag(tag, shown))
    {
        tags.insert(0, (shown.to_string(), 0));
    }
    if tags.is_empty() {
        ui.menu_label("No task in this list has a tag");
        return picked;
    }
    ui.menu_separator();
    for (n, (tag, count)) in tags.into_iter().enumerate() {
        ui.key(n, |ui| {
            let on = shown.is_some_and(|shown| same_tag(shown, &tag));
            let item = ui.menu_item(format_args!("#{tag}  ·  {count}")).when(on, |item| item.checked(true));
            if item.clicked() {
                picked = Some(Some(tag));
            }
        });
    }
    picked
}

/// A date as the date picker holds it.
fn to_picker(date: Date) -> Option<cpui::Date> {
    cpui::Date::new(date.year(), date.month() as u8, date.day() as u8)
}

/// Where the word before `caret` starts: back over spaces and punctuation, then back over
/// letters and digits. An apostrophe inside a word is part of it.
pub fn word_start(text: &str, caret: usize) -> usize {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut start = caret;
    let mut before = text[..caret].char_indices().rev().peekable();
    while let Some(&(at, c)) = before.peek()
        && !is_word(c)
    {
        start = at;
        before.next();
    }
    while let Some(&(at, c)) = before.peek() {
        let inside = matches!(c, '\'' | '’') && text[..at].chars().next_back().is_some_and(is_word);
        if !is_word(c) && !inside {
            break;
        }
        start = at;
        before.next();
    }
    start
}

/// Deletes the word before the caret of the text field `input`, or its selection, when the
/// keys for that were pressed and the field has the keyboard.
fn word_delete(ui: &mut Ui<'_>, input: &Response, text: &str, pressed: &mut bool) {
    if !*pressed || !input.focused() {
        return;
    }
    *pressed = false;
    let Some(selection) = ui.text_selection(input) else {
        return;
    };
    let mut range = selection.range();
    if range.end > text.len() || !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
        return;
    }
    if range.is_empty() {
        range.start = word_start(text, range.end);
    }
    if !range.is_empty() {
        ui.replace_text(input, range, "");
    }
}

/// A date as a person says it: `Today`, `Dec 22`, or `Dec 22, 2025` in another year.
fn short_date(date: Date, today: Date) -> String {
    match (date - today).num_days() {
        0 => "Today".to_string(),
        1 => "Tomorrow".to_string(),
        -1 => "Yesterday".to_string(),
        _ if date.year() == today.year() => date.format("%b %-d").to_string(),
        _ => date.format("%b %-d, %Y").to_string(),
    }
}

/// One problem, with the buttons that settle it.
fn problem(ui: &mut Ui<'_>, issue: &Issue, action: &mut Option<Action>) {
    match issue {
        Issue::OrphanNotes { path, suggested } => {
            ui.text(format_args!("No task links to {path}")).font_medium();
            ui.row().gap(8).items_center().children(|ui| {
                if let Some(task) = suggested {
                    let label = match task.task.id {
                        Some(id) => format!("Link to task {id}: {}", task.task.title),
                        None => format!("Link to: {}", task.task.title),
                    };
                    if ui.button(label).primary().small().clicked() {
                        *action = Some(Action::LinkNotes(task.task_ref(), path.clone()));
                    }
                }
                if ui.button("Open").outline().small().clicked() {
                    *action = Some(Action::OpenNotes(path.clone()));
                }
                let aside = ui.button("Set aside").outline().small();
                if aside.tooltip("Moves the file to context/archive").clicked() {
                    *action = Some(Action::SetAsideNotes(path.clone()));
                }
            });
        }
        Issue::MissingNotes { task } => {
            let link = task.task.notes.as_deref().unwrap_or_default();
            ui.text(format_args!("\"{}\" links to notes that are not there", task.task.title)).font_medium();
            ui.text(format_args!("{}, line {}: {link}", task.list.file_name(), task.line)).text_sm().muted();
            ui.row().gap(8).children(|ui| {
                if ui.button("Remove the link").outline().small().clicked() {
                    *action = Some(Action::UnlinkNotes(task.task_ref()));
                }
            });
        }
        Issue::SharedId { id, tasks } => {
            ui.text(format_args!("{} tasks share id {id}", tasks.len())).font_medium();
            for (n, task) in tasks.iter().enumerate() {
                ui.key(n, |ui| {
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.text(format_args!("{}, line {}: {}", task.list.file_name(), task.line, task.task.title))
                            .text_sm()
                            .truncate();
                        ui.spacer();
                        // The first keeps the id, as it does for `todo check --fix`.
                        if n > 0 && ui.button("Give a new id").outline().small().clicked() {
                            *action = Some(Action::Renumber(task.task_ref()));
                        }
                    });
                });
            }
        }
    }
}

/// Opens a file or folder with the app the system uses for it.
fn open(path: &std::path::Path) {
    let path = path.to_path_buf();
    // Waited for on a thread of its own, so the finished process is cleaned up.
    std::thread::spawn(move || {
        let _ = std::process::Command::new("open").arg(path).status();
    });
}

impl App for TodoApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.start_watching(ui);
        // Bottom left, where a message covers no button.
        ui.set_toast_position(ToastPosition::BottomLeft);
        // The watcher also sees the window's own writes. Those are already on screen.
        if self.changed.swap(false, Ordering::Relaxed) && self.store.stamp() != self.snapshot.stamp {
            self.reload();
        }
        self.menu_open = std::mem::take(&mut self.menu_seen);
        let mut action = None;
        self.shortcuts(ui, &mut action);
        // The text size is a zoom of the whole window, so the rows and the buttons grow with
        // the text.
        if ui.zoom() != self.text_size {
            ui.set_zoom(self.text_size);
        }
        ui.column().fill().p(12).gap(10).children(|ui| {
            self.toolbar(ui, &mut action);
            match self.view {
                View::Problems => self.problems(ui, &mut action),
                _ => {
                    self.quick_add(ui, &mut action);
                    self.table(ui, &mut action);
                }
            }
            self.footer(ui, &mut action);
        });
        self.edit_dialog(ui, &mut action);
        if let Some(action) = action {
            self.run(action, ui);
        }
        if let Some((text, error)) = self.message.take() {
            match error {
                true => ui.toast(text).danger(),
                false => ui.toast(text),
            };
        }
    }
}
