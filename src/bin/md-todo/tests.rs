//! Tests that run the real window without a screen: they draw frames into memory, send it
//! keys and clicks, and then read the files it wrote.
//!
//! Set `MD_TODO_SHOTS` to a folder to also save a picture of the window at each `shot`.

mod shots;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use cpui::{Context, Key, Offscreen, Shortcut, Theme};
use md_todo::Store;

use crate::app::{TodoApp, View};

const WIDTH: f32 = 1040.0;
const HEIGHT: f32 = 680.0;

const TODO: &str = "\
# Todo

- [ ] Renew passport #personal P1 due:2026-12-20 created:2026-12-01 id:1 [notes](context/1-renew-passport.md)
- [ ] Book flights for the offsite #travel #work P0 due:2026-12-28 created:2026-12-10 id:2
- [ ] Review Q1 roadmap draft #work P2 due:2027-01-05 created:2026-12-15 id:3
- [ ] Call the dentist #personal due:2026-12-29 created:2026-12-20 id:4
- [ ] Write the launch blog post #work #writing P3 created:2026-12-21 id:5
- [ ] Fix the flaky deploy check #work #eng P1 due:2027-02-01 created:2026-12-22 id:6
";

const DONE: &str = "\
# Done

- [x] Send the holiday card list #personal created:2026-12-02 done:2026-12-27 id:7
- [x] Ship the pricing page #work P1 due:2026-12-18 created:2026-12-05 done:2026-12-17 id:8
";

const ARCHIVE: &str = "\
# Archive

- [x] Plan the 2025 offsite #work created:2025-10-01 done:2025-11-02 archived:2025-11-20 id:9
- [ ] Learn to juggle #personal P3 created:2026-03-01 archived:2026-06-01 id:10
";

const NOTES: &str = "# Renew passport\n\nThe form is DS-82. Photos are in the top drawer.\n";

/// A window on a fresh todo folder, which is removed when the test ends.
struct Rig {
    ctx: Context,
    target: Offscreen,
    app: TodoApp,
    store: Store,
    shots: u32,
    name: &'static str,
}

impl Rig {
    /// A folder with a few tasks in every list.
    fn new(name: &'static str) -> Rig {
        Rig::with(name, |rig| {
            rig.write("todo.md", TODO);
            rig.write("done.md", DONE);
            rig.write("archive.md", ARCHIVE);
            rig.write("context/1-renew-passport.md", NOTES);
        })
    }

    /// An empty folder.
    fn empty(name: &'static str) -> Rig {
        Rig::with(name, |_| {})
    }

    fn with(name: &'static str, seed: impl FnOnce(&Seed)) -> Rig {
        let theme = match std::env::var_os("MD_TODO_DARK") {
            Some(_) => Theme::dark(),
            None => Theme::light(),
        };
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        Rig::build(name, theme, 1.0, today, seed)
    }

    /// A window drawn with `theme` at `scale` pixels to the point, on a day taken as today.
    fn build(name: &'static str, mut theme: Theme, scale: f32, today: chrono::NaiveDate, seed: impl FnOnce(&Seed)) -> Rig {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let folder = format!("md-todo-ui-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(folder);
        let _ = fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap().with_today(today);
        seed(&Seed(dir));
        // Motion is off, so one frame shows a dialog fully open.
        theme.motion = 0.0;
        let mut rig = Rig {
            ctx: Context::new(theme),
            target: Offscreen::new(WIDTH, HEIGHT, scale).unwrap(),
            app: TodoApp::new(store.clone()).without_watcher(),
            store,
            shots: 0,
            name,
        };
        rig.settle();
        rig
    }

    fn frame(&mut self) {
        self.ctx.frame(&mut self.target, &mut self.app);
    }

    /// Draws until what was asked for has been done and shown.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame();
        }
    }

    fn shortcut(&mut self, shortcut: Shortcut) {
        self.ctx.input.push_shortcut(shortcut);
        self.settle();
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.push_key(key);
        self.settle();
    }

    fn type_text(&mut self, text: &str) {
        self.ctx.input.text.push_str(text);
        self.settle();
    }

    fn click(&mut self, x: f32, y: f32) {
        // The pointer rests there first, as a hand does: what shows on hover is then shown.
        self.ctx.input.pointer = Some((x, y));
        self.frame();
        self.frame();
        self.ctx.input.pressed = true;
        self.ctx.input.down = true;
        self.frame();
        self.ctx.input.down = false;
        self.ctx.input.released = true;
        self.settle();
    }

    /// A click with Command held, which adds a row to the rows selected or takes it out.
    fn command_click(&mut self, x: f32, y: f32) {
        self.ctx.input.command = true;
        self.click(x, y);
        self.ctx.input.command = false;
    }

    /// A click with Shift held, which selects every row from the one last clicked.
    fn shift_click(&mut self, x: f32, y: f32) {
        self.ctx.input.shift = true;
        self.click(x, y);
        self.ctx.input.shift = false;
    }

    fn right_click(&mut self, x: f32, y: f32) {
        self.ctx.input.pointer = Some((x, y));
        self.frame();
        self.ctx.input.secondary = true;
        self.settle();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.store.dir().join(name)).unwrap()
    }

    fn write(&self, name: &str, text: &str) {
        Seed(self.store.dir().to_path_buf()).write(name, text);
    }

    /// The titles in a list, in file order.
    fn titles(&self, list: md_todo::List) -> Vec<String> {
        let snapshot = self.store.load().unwrap();
        snapshot.list(list).iter().map(|item| item.task.title.clone()).collect()
    }

    /// Saves a picture of the window when `MD_TODO_SHOTS` names a folder.
    fn shot(&mut self, what: &str) {
        let Some(folder) = std::env::var_os("MD_TODO_SHOTS") else {
            return;
        };
        self.shots += 1;
        let path = PathBuf::from(folder).join(format!("{}-{}-{what}.png", self.name, self.shots));
        let snapshot = self.target.snapshot();
        let opaque: Vec<u32> = snapshot.pixels.iter().map(|pixel| pixel | 0xff00_0000).collect();
        write_png(&path, snapshot.width, snapshot.height, &opaque);
    }
}

/// Writes a PNG file. A pixel is `0xAARRGGBB`, its color not multiplied by its alpha.
fn write_png(path: &Path, width: u32, height: u32, pixels: &[u32]) {
    let stride = width as usize * 4;
    let rgba = |row: &[u32]| -> Vec<u8> {
        row.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect()
    };
    // Each row is stored as it is, as its difference from the pixel to the left, or from the
    // row above: whichever leaves the smallest numbers, which then pack best.
    let mut data = Vec::with_capacity((stride + 1) * height as usize);
    let mut above = vec![0u8; stride];
    for row in pixels.chunks(width as usize) {
        let row = rgba(row);
        let left: Vec<u8> = (0..stride).map(|i| row[i].wrapping_sub(if i < 4 { 0 } else { row[i - 4] })).collect();
        let up: Vec<u8> = (0..stride).map(|i| row[i].wrapping_sub(above[i])).collect();
        let weight = |bytes: &[u8]| bytes.iter().map(|&b| u64::from((b as i8).unsigned_abs())).sum::<u64>();
        let choices = [(0u8, &row), (1, &left), (2, &up)];
        let (filter, bytes) = choices.into_iter().min_by_key(|(_, bytes)| weight(bytes)).unwrap();
        data.push(filter);
        data.extend_from_slice(bytes);
        above = row;
    }
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&data, 9);

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], body: &[u8]| {
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        let mut crc = !0u32;
        for &byte in &out[start..] {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
            }
        }
        out.extend_from_slice(&(!crc).to_be_bytes());
    };
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    // 8 bits a channel, color with alpha.
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &header);
    chunk(b"IDAT", &packed);
    chunk(b"IEND", &[]);
    fs::write(path, out).unwrap();
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.store.dir());
    }
}

struct Seed(PathBuf);

impl Seed {
    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

#[test]
fn every_view_draws() {
    let mut rig = Rig::new("views");
    rig.shot("todo");
    rig.shortcut(Shortcut::command('2'));
    rig.shot("done");
    rig.shortcut(Shortcut::command('3'));
    rig.shot("archive");
    rig.app.set_view(View::Todo);
    rig.settle();
    rig.shot("todo-again");
}

#[test]
fn an_empty_folder_draws() {
    let mut rig = Rig::empty("empty");
    rig.shot("todo");
    assert_eq!(rig.read("todo.md"), "# Todo\n\n");
}

/// Where row `n` of the table is, counted from 0.
fn row_y(n: usize) -> f32 {
    152.0 + 36.0 * n as f32
}

#[test]
fn typing_a_task_and_pressing_enter_adds_it() {
    let mut rig = Rig::new("add");
    // The quick add field has the keyboard when the window opens.
    rig.type_text("Buy a tent #camping P2 due:2027-01-10");
    rig.shot("typed");
    rig.key(Key::Enter);
    rig.shot("added");
    let todo = rig.read("todo.md");
    let last = todo.lines().last().unwrap();
    assert_eq!(last, "- [ ] Buy a tent #camping P2 due:2027-01-10 created:2026-12-28 id:11");
    // Every other line is as it was.
    assert!(todo.starts_with(TODO));

    // The field is empty again and still has the keyboard, so tasks can be typed in a row.
    rig.type_text("Second one");
    rig.key(Key::Enter);
    assert_eq!(rig.read("todo.md").lines().last().unwrap(), "- [ ] Second one created:2026-12-28 id:12");
}

#[test]
fn an_empty_line_adds_nothing() {
    let mut rig = Rig::new("add-empty");
    rig.type_text("   ");
    rig.key(Key::Enter);
    assert_eq!(rig.read("todo.md"), TODO);
}

#[test]
fn the_checkbox_completes_and_reopens() {
    let mut rig = Rig::new("check");
    // Row 0 is "Renew passport", the most overdue.
    rig.click(32.0, row_y(0));
    rig.shot("completed");
    assert!(!rig.read("todo.md").contains("Renew passport"));
    let done = rig.read("done.md");
    let line = "- [x] Renew passport #personal P1 due:2026-12-20 created:2026-12-01 done:2026-12-28 id:1 [notes](context/1-renew-passport.md)";
    assert_eq!(done.lines().last().unwrap(), line);

    // In Done, the newest is first. Unticking it puts it back.
    rig.shortcut(Shortcut::command('2'));
    rig.shot("done-view");
    rig.click(32.0, 110.0);
    assert_eq!(rig.read("done.md"), DONE);
    let todo = rig.read("todo.md");
    let line = "- [ ] Renew passport #personal P1 due:2026-12-20 created:2026-12-01 id:1 [notes](context/1-renew-passport.md)";
    assert_eq!(todo.lines().last().unwrap(), line);
}

#[test]
fn keys_complete_and_archive_the_selected_task() {
    let mut rig = Rig::new("keys");
    rig.click(200.0, row_y(1));
    rig.shot("selected");
    rig.shortcut(Shortcut::command('d'));
    assert!(rig.read("done.md").contains("- [x] Book flights for the offsite"));
    // The selection stays on the same row, which now holds the next task.
    rig.shortcut(Shortcut::command(Key::Backspace));
    rig.shot("archived");
    let archive = rig.read("archive.md");
    assert_eq!(archive.lines().last().unwrap(), "- [ ] Call the dentist #personal due:2026-12-29 created:2026-12-20 archived:2026-12-28 id:4");
    assert_eq!(rig.titles(md_todo::List::Todo).len(), 4);

    // Unarchive from the archive view.
    rig.shortcut(Shortcut::command('3'));
    rig.click(200.0, 110.0);
    rig.shot("archive-selected");
    rig.shortcut(Shortcut::command(Key::Backspace));
    assert_eq!(rig.titles(md_todo::List::Todo).len(), 5);
    assert_eq!(rig.titles(md_todo::List::Archive).len(), 2);
}

#[test]
fn the_edit_sheet_changes_a_task_and_its_notes() {
    let mut rig = Rig::new("edit");
    rig.click(200.0, row_y(0));
    rig.shortcut(Shortcut::command('e'));
    rig.shot("sheet");
    // The title has the keyboard. Select all of it and type a new one.
    rig.shortcut(Shortcut::command('a'));
    rig.type_text("Renew my passport");
    rig.shot("retitled");
    rig.shortcut(Shortcut::command(Key::Enter));
    rig.shot("saved");
    let todo = rig.read("todo.md");
    let line = "- [ ] Renew my passport #personal P1 due:2026-12-20 created:2026-12-01 id:1 [notes](context/1-renew-passport.md)";
    assert_eq!(todo.lines().nth(2).unwrap(), line);
    // The notes were not touched, so the file was not either.
    assert_eq!(rig.read("context/1-renew-passport.md"), NOTES);
}

#[test]
fn escape_leaves_the_task_alone() {
    let mut rig = Rig::new("edit-cancel");
    rig.click(200.0, row_y(0));
    rig.key(Key::Enter);
    rig.shortcut(Shortcut::command('a'));
    rig.type_text("Something else");
    rig.key(Key::Escape);
    rig.shot("closed");
    assert_eq!(rig.read("todo.md"), TODO);
    // A second edit starts from the task, not from what was typed before.
    rig.shortcut(Shortcut::command('e'));
    rig.shortcut(Shortcut::command(Key::Enter));
    assert_eq!(rig.read("todo.md"), TODO);
}

#[test]
fn search_narrows_the_list() {
    let mut rig = Rig::new("search");
    rig.shortcut(Shortcut::command('f'));
    rig.type_text("#work");
    rig.shot("work");
    // Completing the first match completes that task, not the first task of the full list.
    rig.click(32.0, row_y(0));
    rig.shot("after");
    assert!(rig.read("done.md").contains("- [x] Book flights for the offsite"));
}

#[test]
fn a_change_on_disk_shows_up() {
    let mut rig = Rig::new("reload");
    let added = format!("{TODO}- [ ] Written by an agent #agent id:50\n");
    rig.write("todo.md", &added);
    rig.app.files_changed();
    rig.settle();
    rig.shot("reloaded");
    // The window now knows the task: selecting the last row and completing it moves it.
    rig.click(200.0, row_y(6));
    rig.shortcut(Shortcut::command('d'));
    assert_eq!(rig.read("done.md").lines().last().unwrap(), "- [x] Written by an agent #agent done:2026-12-28 id:50");
}

#[test]
fn the_watcher_notices_a_write() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    struct Grab(Option<cpui::Waker>);
    impl cpui::App for Grab {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            self.0 = Some(ui.waker());
        }
    }
    let rig = Rig::new("watch");
    let mut grab = Grab(None);
    let mut ctx = Context::new(Theme::light());
    let mut target = Offscreen::new(100.0, 100.0, 1.0).unwrap();
    ctx.frame(&mut target, &mut grab);

    let changed = Arc::new(AtomicBool::new(false));
    crate::watch::start(rig.store.clone(), rig.store.stamp(), grab.0.unwrap(), changed.clone());
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert!(!changed.load(Ordering::Relaxed), "nothing changed yet");
    rig.write("todo.md", &format!("{TODO}- [ ] One more\n"));
    let start = std::time::Instant::now();
    while !changed.load(Ordering::Relaxed) {
        assert!(start.elapsed().as_secs() < 5, "the watcher never noticed");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn the_edit_sheet_writes_notes_tags_and_priority() {
    let mut rig = Rig::new("edit-fields");
    // "Book flights for the offsite" has no notes yet.
    rig.click(200.0, row_y(1));
    rig.key(Key::Enter);
    rig.shot("open");
    // Tags.
    rig.click(800.0, 170.0);
    rig.shortcut(Shortcut::command('a'));
    rig.type_text("travel, #urgent");
    // Notes.
    rig.click(800.0, 450.0);
    rig.type_text("Aisle seat. Leave Sunday night.");
    rig.shot("filled");
    rig.click(982.0, 636.0);
    rig.shot("saved");
    let todo = rig.read("todo.md");
    let line = "- [ ] Book flights for the offsite #travel #urgent P0 due:2026-12-28 created:2026-12-10 id:2 [notes](context/2-book-flights-for-the-offsite.md)";
    assert_eq!(todo.lines().nth(3).unwrap(), line);
    let notes = rig.read("context/2-book-flights-for-the-offsite.md");
    assert!(notes.contains("Aisle seat. Leave Sunday night."), "{notes}");
}

#[test]
fn the_right_click_menu_acts_on_the_row_under_it() {
    let mut rig = Rig::new("menu");
    // Another row is selected first, so the menu has to move the selection to its own row.
    rig.click(200.0, row_y(0));
    rig.right_click(200.0, row_y(2));
    rig.shot("menu");
    // "Archive" in the menu, under "Priority" and "Due".
    rig.click(258.0, 354.0);
    rig.shot("archived");
    assert_eq!(rig.titles(md_todo::List::Archive).last().unwrap(), "Call the dentist");
    assert_eq!(rig.titles(md_todo::List::Todo).len(), 5);
}

#[test]
fn problems_show_and_can_be_settled() {
    let mut rig = Rig::new("problems");
    // A notes file that no task links to, named for task 3.
    rig.write("context/3-review-q1-roadmap-draft.md", "# Roadmap\n\nAsk Dana for the numbers.\n");
    // A notes file for no task at all.
    rig.write("context/99-old-idea.md", "An old idea.\n");
    // A link to notes that are not there, and two tasks with one id.
    let broken = format!("{TODO}- [ ] Broken link id:20 [notes](context/20-gone.md)\n- [ ] Copy of the dentist task id:4\n");
    rig.write("todo.md", &broken);
    rig.app.files_changed();
    rig.settle();
    rig.shot("badge");
    rig.shortcut(Shortcut::command('4'));
    rig.shot("problems");

    // Settled from the bottom up, so the cards above stay where they are.
    // "Set aside" the file that belongs to no task.
    rig.click(114.0, 407.0);
    assert!(!rig.store.dir().join("context/99-old-idea.md").exists());
    assert_eq!(rig.read("context/archive/99-old-idea.md"), "An old idea.\n");
    // "Link to task 3".
    rig.click(137.0, 327.0);
    let todo = rig.read("todo.md");
    assert!(todo.contains("id:3 [notes](context/3-review-q1-roadmap-draft.md)"), "{todo}");
    // "Remove the link" that leads nowhere.
    rig.click(75.0, 247.0);
    let todo = rig.read("todo.md");
    assert!(todo.contains("- [ ] Broken link id:20\n"), "{todo}");
    rig.shot("one-left");
    // "Give a new id" to the second task with id 4. The first keeps it.
    rig.click(970.0, 147.0);
    let todo = rig.read("todo.md");
    assert!(todo.contains("- [ ] Call the dentist #personal due:2026-12-29 created:2026-12-20 id:4\n"), "{todo}");
    assert!(todo.contains("- [ ] Copy of the dentist task id:21\n"), "{todo}");
    // Nothing is left, so the view goes away.
    rig.shot("settled");
    assert!(rig.store.check(&rig.store.load().unwrap()).unwrap().is_empty());
}

#[test]
fn arrow_keys_move_the_selection() {
    let mut rig = Rig::new("arrows");
    rig.click(200.0, row_y(0));
    rig.key(Key::Down);
    rig.key(Key::Down);
    rig.shot("moved");
    rig.shortcut(Shortcut::command('d'));
    assert_eq!(rig.read("done.md").lines().last().unwrap(), "- [x] Call the dentist #personal due:2026-12-29 created:2026-12-20 done:2026-12-28 id:4");
}

#[test]
fn the_row_buttons_edit_and_archive() {
    let mut rig = Rig::new("row-buttons");
    // The archive button of the row under the pointer.
    rig.click(981.0, row_y(2));
    assert_eq!(rig.titles(md_todo::List::Archive).last().unwrap(), "Call the dentist");
    // The edit button opens the sheet for its row.
    rig.click(955.0, row_y(0));
    rig.shot("sheet");
    rig.shortcut(Shortcut::command('a'));
    rig.type_text("Renewed");
    rig.shortcut(Shortcut::command(Key::Enter));
    assert!(rig.read("todo.md").contains("- [ ] Renewed #personal P1 due:2026-12-20 created:2026-12-01 id:1 "));
}

#[test]
fn a_header_click_sorts() {
    let mut rig = Rig::new("sort");
    rig.click(84.0, 115.0);
    rig.shot("by-title");
    // First by title is "Book flights for the offsite".
    rig.click(32.0, row_y(0));
    assert!(rig.read("done.md").contains("- [x] Book flights for the offsite"));
    // Sorting never rewrites a file: only the one completed task moved.
    assert_eq!(rig.titles(md_todo::List::Todo), ["Renew passport", "Review Q1 roadmap draft", "Call the dentist", "Write the launch blog post", "Fix the flaky deploy check"]);
}

#[test]
fn clearing_the_date_and_the_priority() {
    let mut rig = Rig::new("clear");
    rig.click(200.0, row_y(0));
    rig.key(Key::Enter);
    // "Clear" beside the date.
    rig.click(987.0, 240.0);
    rig.shot("cleared");
    // The priority select, then "None" in its list.
    rig.click(677.0, 240.0);
    rig.shot("priorities");
    rig.click(620.0, 278.0);
    rig.shot("chosen");
    // The select has the keyboard now. Command Enter still saves.
    rig.shortcut(Shortcut::command(Key::Enter));
    let line = "- [ ] Renew passport #personal created:2026-12-01 id:1 [notes](context/1-renew-passport.md)";
    assert_eq!(rig.read("todo.md").lines().nth(2).unwrap(), line);
}

#[test]
fn a_task_that_is_gone_is_reported_not_guessed() {
    let mut rig = Rig::new("gone");
    // Someone removes the first task, and the window has not noticed yet.
    let without: String = TODO.lines().filter(|line| !line.contains("id:1 ")).map(|line| format!("{line}\n")).collect();
    rig.write("todo.md", &without);
    rig.click(32.0, row_y(0));
    rig.shot("reported");
    assert_eq!(rig.read("todo.md"), without);
    assert_eq!(rig.read("done.md"), DONE);
    // The window now shows the files as they are: row 0 is the next task.
    rig.click(32.0, row_y(0));
    assert!(rig.read("done.md").contains("- [x] Book flights for the offsite"));
}

#[test]
fn saving_keeps_what_someone_else_changed_meanwhile() {
    let mut rig = Rig::new("meanwhile");
    rig.click(200.0, row_y(0));
    rig.key(Key::Enter);
    rig.shortcut(Shortcut::command('a'));
    rig.type_text("Renew my passport");
    // While the sheet is open, an agent raises the priority and adds a tag and a task.
    let theirs = TODO.replace("Renew passport #personal P1", "Renew passport #personal #gov P0") + "- [ ] From the agent id:30\n";
    rig.write("todo.md", &theirs);
    rig.shortcut(Shortcut::command(Key::Enter));
    let todo = rig.read("todo.md");
    let line = "- [ ] Renew my passport #personal #gov P0 due:2026-12-20 created:2026-12-01 id:1 [notes](context/1-renew-passport.md)";
    assert_eq!(todo.lines().nth(2).unwrap(), line);
    assert_eq!(todo.lines().last().unwrap(), "- [ ] From the agent id:30");
}

/// Run with `cargo test --release --bin md-todo -- --ignored --nocapture`.
#[test]
#[ignore = "a timing, not a check"]
fn ten_thousand_tasks_by_priority() {
    use std::time::Instant;

    let todo = ten_thousand();
    let mut rig = Rig::with("big-grouped", |seed| seed.write("todo.md", &todo));
    let mut time = |what: &str, f: &mut dyn FnMut(&mut Rig)| {
        let start = Instant::now();
        f(&mut rig);
        println!("{what}: {:?}", start.elapsed());
    };
    time("view by priority", &mut |rig| view_by_priority(rig));
    time("one idle frame in that view", &mut |rig| rig.frame());
    time("100 frames while scrolling that view", &mut |rig| {
        rig.ctx.input.pointer = Some((500.0, 400.0));
        for _ in 0..100 {
            rig.ctx.input.scroll = -400.0;
            rig.frame();
        }
    });
    time("set a priority in that view", &mut |rig| {
        rig.click(725.0, row_y(1));
        rig.click(750.0, row_y(1) + 62.0);
    });
    time("bigger text", &mut |rig| rig.shortcut(Shortcut::command('=')));
    assert_eq!(rig.app.headings(), ["P0 2499", "P1 2501", "P2 2500", "P3 2500"]);
}

/// Prints how long `f` takes.
fn timed(rig: &mut Rig, what: &str, f: impl FnOnce(&mut Rig)) {
    let start = std::time::Instant::now();
    f(rig);
    println!("{what}: {:?}", start.elapsed());
}

/// A todo.md with ten thousand tasks, a quarter of them in each priority.
fn ten_thousand() -> String {
    let mut todo = String::from("# Todo\n\n");
    for i in 1..=10_000u32 {
        let (tag, priority, day) = (["work", "home", "eng", "travel"][i as usize % 4], i % 4, 1 + i % 28);
        todo += &format!("- [ ] Task number {i} with a title of usual length #{tag} P{priority} due:2027-01-{day:02} created:2026-12-01 id:{i}\n");
    }
    todo
}

#[test]
#[ignore = "a timing, not a check"]
fn ten_thousand_tasks() {
    use std::time::Instant;

    let todo = ten_thousand();
    let start = Instant::now();
    let mut rig = Rig::with("big", |seed| seed.write("todo.md", &todo));
    println!("open and first frames: {:?}", start.elapsed());

    let mut time = |what: &str, f: &mut dyn FnMut(&mut Rig)| {
        let start = Instant::now();
        f(&mut rig);
        println!("{what}: {:?}", start.elapsed());
    };
    time("one idle frame", &mut |rig| rig.frame());
    time("100 frames while scrolling", &mut |rig| {
        rig.ctx.input.pointer = Some((500.0, 400.0));
        for _ in 0..100 {
            rig.ctx.input.scroll = -400.0;
            rig.frame();
        }
    });
    time("add a task, with the redraw", &mut |rig| {
        rig.shortcut(Shortcut::command('n'));
        rig.type_text("One more #work P1");
        rig.key(Key::Enter);
    });
    time("search, typed letter by letter", &mut |rig| {
        rig.shortcut(Shortcut::command('f'));
        for letter in ["t", "a", "s", "k", " ", "9", "9"] {
            rig.type_text(letter);
        }
    });
    time("complete the first match", &mut |rig| rig.click(32.0, row_y(0)));
    time("sort by title", &mut |rig| rig.click(84.0, 115.0));
    assert_eq!(rig.titles(md_todo::List::Todo).len(), 10_000);
    assert_eq!(rig.titles(md_todo::List::Done).len(), 1);

    // Several tasks at once. The search is cleared first, so every task is shown.
    timed(&mut rig, "clear the search", |rig| {
        rig.shortcut(Shortcut::command('f'));
        rig.key(Key::SelectAll);
        rig.key(Key::Backspace);
    });
    timed(&mut rig, "select some 200 tasks with a Shift click", |rig| {
        rig.click(200.0, row_y(0));
        rig.ctx.input.pointer = Some((500.0, 400.0));
        rig.ctx.input.scroll = -36.0 * 190.0;
        rig.frame();
        rig.shift_click(200.0, row_y(9));
    });
    let (picked, before) = (rig.app.picked_titles().len(), rig.read("todo.md").matches(" P3 ").count());
    assert!((150..=250).contains(&picked), "{picked} tasks are selected");
    timed(&mut rig, "set the priority of those", |rig| {
        rig.click(725.0, row_y(9));
        rig.click(750.0, row_y(9) + 142.0);
    });
    // About a quarter of them were P3 already.
    let after = rig.read("todo.md").matches(" P3 ").count();
    assert!(after > before + picked / 2 && after <= before + picked, "{before} then {after}");
    // A click on a row gives the list the keyboard.
    rig.click(200.0, row_y(3));
    timed(&mut rig, "select all ten thousand", |rig| rig.key(Key::SelectAll));
    assert_eq!(rig.app.picked_titles().len(), 10_000);
    timed(&mut rig, "one idle frame with all selected", |rig| rig.frame());
    timed(&mut rig, "set the due date of all ten thousand", |rig| {
        rig.click(830.0, row_y(9));
        rig.click(850.0, row_y(9) + 57.0);
    });
    assert_eq!(rig.read("todo.md").matches(" due:2026-12-28 ").count(), 10_000);
}

#[test]
fn command_enter_saves_from_the_notes() {
    let mut rig = Rig::new("notes-save");
    rig.click(200.0, row_y(3));
    rig.key(Key::Enter);
    rig.click(800.0, 450.0);
    rig.type_text("Bring the deck.");
    rig.key(Key::Enter);
    rig.type_text("Ask about hiring.");
    rig.shortcut(Shortcut::command(Key::Enter));
    rig.shot("saved");
    // Enter made a new line. Command Enter saved and added nothing.
    assert_eq!(rig.read("context/3-review-q1-roadmap-draft.md"), "Bring the deck.\nAsk about hiring.\n");
    assert!(rig.read("todo.md").contains("id:3 [notes](context/3-review-q1-roadmap-draft.md)"));
}

#[test]
fn command_backspace_in_a_text_field_archives_nothing() {
    let mut rig = Rig::new("typing");
    rig.click(200.0, row_y(0));
    // The quick add field takes the keyboard. A row is still selected.
    rig.shortcut(Shortcut::command('n'));
    rig.type_text("half a thought");
    rig.shortcut(Shortcut::command(Key::Backspace));
    rig.shot("typing");
    assert_eq!(rig.read("todo.md"), TODO);
    assert_eq!(rig.read("archive.md"), ARCHIVE);
    // The same holds in the search field.
    rig.shortcut(Shortcut::command('f'));
    rig.type_text("pass");
    rig.shortcut(Shortcut::command(Key::Backspace));
    assert_eq!(rig.read("todo.md"), TODO);
}

#[test]
fn a_task_cannot_be_saved_without_a_title() {
    let mut rig = Rig::new("no-title");
    rig.click(200.0, row_y(0));
    rig.key(Key::Enter);
    rig.shortcut(Shortcut::command('a'));
    rig.key(Key::Backspace);
    rig.shortcut(Shortcut::command(Key::Enter));
    rig.shot("refused");
    assert_eq!(rig.read("todo.md"), TODO);
    // The sheet is still open: typing a title and saving works.
    rig.type_text("Passport");
    rig.shortcut(Shortcut::command(Key::Enter));
    assert!(rig.read("todo.md").contains("- [ ] Passport #personal P1 due:2026-12-20"));
}

#[test]
fn a_failed_save_keeps_the_sheet_open() {
    let mut rig = Rig::new("failed-save");
    rig.click(200.0, row_y(0));
    rig.key(Key::Enter);
    rig.shortcut(Shortcut::command('a'));
    rig.type_text("Typed with care");
    // The task is removed while the sheet is open.
    let without: String = TODO.lines().filter(|line| !line.contains("id:1 ")).map(|line| format!("{line}\n")).collect();
    rig.write("todo.md", &without);
    rig.shortcut(Shortcut::command(Key::Enter));
    rig.shot("failed");
    assert_eq!(rig.read("todo.md"), without);
    // What was typed is still there to copy. Escape closes the sheet.
    rig.key(Key::Escape);
    rig.shot("closed");
    assert_eq!(rig.read("todo.md"), without);
}

/// Line `n` of todo.md, counted from the first task.
fn todo_line(rig: &Rig, n: usize) -> String {
    rig.read("todo.md").lines().nth(n + 2).unwrap().to_string()
}

#[test]
fn the_date_cell_sets_today_tomorrow_and_a_week() {
    let mut rig = Rig::new("due");
    // "Renew passport" is overdue. A click on its date opens the quick dates.
    rig.click(835.0, row_y(0));
    rig.shot("menu");
    // "Tomorrow".
    rig.click(850.0, 214.0);
    rig.shot("tomorrow");
    let line = "- [ ] Renew passport #personal P1 due:2026-12-29 created:2026-12-01 id:1 [notes](context/1-renew-passport.md)";
    assert_eq!(todo_line(&rig, 0), line);
    // The task moved down the list, below the one due today.
    assert_eq!(rig.app.shown()[..2], ["Book flights for the offsite", "Renew passport"]);

    // The last task has no date. Its row shows "Set" under the pointer.
    assert_eq!(rig.app.shown()[5], "Write the launch blog post");
    rig.click(830.0, row_y(5));
    rig.shot("no-date");
    // "1 week".
    rig.click(850.0, 422.0);
    assert_eq!(todo_line(&rig, 4), "- [ ] Write the launch blog post #work #writing P3 due:2027-01-04 created:2026-12-21 id:5");

    // A task due today can lose its date: "No date", at the end of the menu.
    rig.click(835.0, row_y(0));
    rig.shot("due-today");
    rig.click(850.0, 307.0);
    assert_eq!(todo_line(&rig, 1), "- [ ] Book flights for the offsite #travel #work P0 created:2026-12-10 id:2");
    // And get it back: "Today".
    assert_eq!(rig.app.shown()[5], "Book flights for the offsite");
    rig.click(830.0, row_y(5));
    rig.click(850.0, 366.0);
    assert_eq!(todo_line(&rig, 1), "- [ ] Book flights for the offsite #travel #work P0 due:2026-12-28 created:2026-12-10 id:2");
}

#[test]
fn the_date_menu_leads_to_the_date_picker() {
    let mut rig = Rig::new("due-pick");
    rig.click(835.0, row_y(1));
    // "Pick a date" opens the edit sheet, which has the calendar.
    rig.click(850.0, 315.0);
    rig.shot("sheet");
    assert_eq!(rig.app.typed().2, Some("Book flights for the offsite"));
    assert_eq!(rig.read("todo.md"), TODO);
}

#[test]
fn the_right_click_menu_sets_a_due_date() {
    let mut rig = Rig::new("due-menu");
    rig.right_click(200.0, row_y(3));
    // "Due" opens the quick dates beside the menu.
    rig.ctx.input.pointer = Some((258.0, 362.0));
    rig.settle();
    rig.settle();
    rig.shot("submenu");
    // "Today".
    rig.click(450.0, 366.0);
    rig.shot("today");
    assert_eq!(todo_line(&rig, 2), "- [ ] Review Q1 roadmap draft #work P2 due:2026-12-28 created:2026-12-15 id:3");
}

#[test]
fn the_edit_sheet_has_quick_dates() {
    let mut rig = Rig::new("due-sheet");
    rig.click(200.0, row_y(0));
    rig.key(Key::Enter);
    // "1 week", under the date.
    rig.click(967.0, 274.0);
    rig.shot("a-week");
    rig.shortcut(Shortcut::command(Key::Enter));
    let line = "- [ ] Renew passport #personal P1 due:2027-01-04 created:2026-12-01 id:1 [notes](context/1-renew-passport.md)";
    assert_eq!(todo_line(&rig, 0), line);
}

#[test]
fn a_click_on_a_tag_shows_only_that_tag() {
    let mut rig = Rig::new("tag");
    // "work" on the second task.
    rig.click(568.0, row_y(1));
    rig.shot("work");
    let work = [
        "Book flights for the offsite",
        "Review Q1 roadmap draft",
        "Fix the flaky deploy check",
        "Write the launch blog post",
    ];
    assert_eq!(rig.app.shown(), work);
    // The click chose a tag. It did not select or open the task.
    assert_eq!(rig.app.typed().2, None);
    // The search narrows what the tag left.
    rig.shortcut(Shortcut::command('f'));
    rig.type_text("flaky");
    assert_eq!(rig.app.shown(), ["Fix the flaky deploy check"]);
    rig.shortcut(Shortcut::command('a'));
    rig.key(Key::Backspace);
    assert_eq!(rig.app.shown(), work);
    // The tag stays on in the other lists.
    rig.shortcut(Shortcut::command('2'));
    assert_eq!(rig.app.shown(), ["Ship the pricing page"]);
    rig.shortcut(Shortcut::command('1'));
    // A click on the tag again shows every task.
    rig.click(568.0, row_y(0));
    rig.shot("all");
    assert_eq!(rig.app.shown().len(), 6);
    assert_eq!(rig.read("todo.md"), TODO);
}

#[test]
fn the_tags_menu_shows_one_tag_and_then_all() {
    let mut rig = Rig::new("tags-menu");
    rig.click(740.0, 28.0);
    rig.shot("menu");
    // "#personal".
    rig.click(640.0, 131.0);
    rig.shot("personal");
    assert_eq!(rig.app.shown(), ["Renew passport", "Call the dentist"]);
    // No task in the archive list has the tag "eng". The list says so.
    rig.shortcut(Shortcut::command('3'));
    assert_eq!(rig.app.shown(), ["Learn to juggle"]);
    // The cross beside the tag shows every tag again.
    rig.click(764.0, 28.0);
    rig.shot("cleared");
    assert_eq!(rig.app.shown().len(), 2);
}

#[test]
fn a_tag_that_no_task_has_says_so() {
    let mut rig = Rig::new("tag-empty");
    // "eng" on "Fix the flaky deploy check".
    rig.click(562.0, row_y(4));
    assert_eq!(rig.app.shown(), ["Fix the flaky deploy check"]);
    rig.shortcut(Shortcut::command('2'));
    rig.shot("none");
    assert!(rig.app.shown().is_empty());
    // The menu still lists the tag, so it can be turned off there.
    rig.click(700.0, 28.0);
    rig.shot("menu");
    rig.click(700.0, 103.0);
    rig.shot("off");
    assert_eq!(rig.app.shown().len(), 2);
}

#[test]
fn command_backspace_deletes_a_word() {
    let mut rig = Rig::new("word");
    rig.shortcut(Shortcut::command('n'));
    rig.type_text("Book flights #travel");
    rig.shortcut(Shortcut::command(Key::Backspace));
    assert_eq!(rig.app.typed().0, "Book flights #");
    // Option Backspace does the same, as in other Mac apps.
    rig.shortcut(Shortcut::new(Key::Backspace).alt());
    assert_eq!(rig.app.typed().0, "Book ");
    // A plain Backspace is still one character.
    rig.key(Key::Backspace);
    assert_eq!(rig.app.typed().0, "Book");
    // With a selection, the selection goes.
    rig.type_text(" a room");
    rig.shortcut(Shortcut::command('a'));
    rig.shortcut(Shortcut::command(Key::Backspace));
    assert_eq!(rig.app.typed().0, "");

    // The search field, which narrows the list as its text changes.
    rig.shortcut(Shortcut::command('f'));
    rig.type_text("deploy zzz");
    assert!(rig.app.shown().is_empty());
    rig.shortcut(Shortcut::command(Key::Backspace));
    assert_eq!(rig.app.typed().1, "deploy ");
    assert_eq!(rig.app.shown(), ["Fix the flaky deploy check"]);

    // The title in the edit sheet.
    rig.click(200.0, row_y(0));
    rig.key(Key::Enter);
    rig.shortcut(Shortcut::command(Key::Backspace));
    rig.shot("title");
    assert_eq!(rig.app.typed().2, Some("Fix the flaky deploy "));
    assert_eq!(rig.read("todo.md"), TODO);
    assert_eq!(rig.read("archive.md"), ARCHIVE);
}

#[test]
fn a_word_starts_after_spaces_and_punctuation() {
    use crate::app::word_start;
    fn start(text: &str) -> &str {
        &text[..word_start(text, text.len())]
    }
    assert_eq!(start("Book flights"), "Book ");
    assert_eq!(start("Book flights  "), "Book ");
    assert_eq!(start("due:fri"), "due:");
    assert_eq!(start("Book #"), "");
    assert_eq!(start("don't"), "");
    assert_eq!(start("final_v7"), "");
    assert_eq!(start("one\ntwo\n"), "one\n");
    assert_eq!(start("café crème"), "café ");
    assert_eq!(start(""), "");
    // From the middle of a word, only what is before the caret goes.
    assert_eq!(word_start("Book flights", 8), 5);
}

#[test]
fn the_priority_cell_sets_a_priority() {
    let mut rig = Rig::new("priority");
    // "Renew passport" is P1. A click on its priority opens the choices.
    rig.click(725.0, row_y(0));
    rig.shot("menu");
    // "P0".
    rig.click(750.0, row_y(0) + 34.0);
    rig.shot("p0");
    let line = "- [ ] Renew passport #personal P0 due:2026-12-20 created:2026-12-01 id:1 [notes](context/1-renew-passport.md)";
    assert_eq!(todo_line(&rig, 0), line);

    // "Call the dentist" has no priority. Its row shows "Set" under the pointer.
    assert_eq!(rig.app.shown()[2], "Call the dentist");
    rig.click(725.0, row_y(2));
    rig.shot("none");
    // "P3", the last choice: a task without a priority has none to take away.
    rig.click(750.0, row_y(2) + 118.0);
    assert_eq!(todo_line(&rig, 3), "- [ ] Call the dentist #personal P3 due:2026-12-29 created:2026-12-20 id:4");

    // "No priority", at the end of the menu.
    rig.click(725.0, row_y(0));
    rig.click(750.0, row_y(0) + 155.0);
    let line = "- [ ] Renew passport #personal due:2026-12-20 created:2026-12-01 id:1 [notes](context/1-renew-passport.md)";
    assert_eq!(todo_line(&rig, 0), line);
    // The click chose a priority. It opened no task.
    assert_eq!(rig.app.typed().2, None);

    // A finished task shows its priority and no menu.
    rig.shortcut(Shortcut::command('2'));
    rig.click(725.0, row_y(1));
    rig.shot("done");
    rig.click(750.0, row_y(1) + 34.0);
    assert_eq!(rig.read("done.md"), DONE);
}

#[test]
fn the_right_click_menu_sets_a_priority() {
    let mut rig = Rig::new("priority-menu");
    rig.right_click(200.0, row_y(3));
    // "Priority" opens the choices beside the menu.
    rig.ctx.input.pointer = Some((258.0, 334.0));
    rig.settle();
    rig.settle();
    rig.shot("submenu");
    // "P0".
    rig.click(450.0, 338.0);
    rig.shot("p0");
    assert_eq!(todo_line(&rig, 2), "- [ ] Review Q1 roadmap draft #work P0 due:2027-01-05 created:2026-12-15 id:3");
}

/// The tasks of the example the view was asked for with, out of order. Today is 2026-12-28.
const BY_PRIORITY: &str = "\
# Todo

- [ ] None no date A created:2026-12-01 id:1
- [ ] P2 no date P2 created:2026-12-01 id:2
- [ ] P1 due in a month P1 due:2027-01-28 created:2026-12-01 id:3
- [ ] None due in five days due:2027-01-02 created:2026-12-01 id:4
- [ ] P0 no date P0 created:2026-12-01 id:5
- [ ] P2 due in four days P2 due:2027-01-01 created:2026-12-01 id:6
- [ ] None no date B created:2026-12-01 id:7
- [ ] P1 due today P1 due:2026-12-28 created:2026-12-01 id:8
- [ ] None due yesterday due:2026-12-27 created:2026-12-01 id:9
- [ ] P2 due three days ago P2 due:2026-12-25 created:2026-12-01 id:10
- [ ] P0 due yesterday P0 due:2026-12-27 created:2026-12-01 id:11
";

/// Opens the View menu and picks "By priority".
fn view_by_priority(rig: &mut Rig) {
    rig.click(654.0, 28.0);
    rig.click(560.0, 94.0);
}

#[test]
fn by_priority_groups_the_tasks_under_their_priority() {
    let mut rig = Rig::with("view", |seed| {
        seed.write("todo.md", BY_PRIORITY);
        // With ids of its own: the two files must not name one task twice.
        seed.write("done.md", &DONE.replace("id:7", "id:20").replace("id:8", "id:21"));
    });
    assert!(rig.app.headings().is_empty());
    rig.click(654.0, 28.0);
    rig.shot("menu");
    rig.click(560.0, 94.0);
    rig.shot("by-priority");
    // No task is P3, so P3 has no heading.
    assert_eq!(rig.app.headings(), ["P0 2", "P1 2", "P2 3", "No priority 4"]);
    // Inside a priority: the soonest due date first, and the tasks without a date last.
    let grouped = [
        "P0 due yesterday",
        "P0 no date",
        "P1 due today",
        "P1 due in a month",
        "P2 due three days ago",
        "P2 due in four days",
        "P2 no date",
        "None due yesterday",
        "None due in five days",
        "None no date A",
        "None no date B",
    ];
    assert_eq!(rig.app.shown(), grouped);
    assert_eq!(rig.read("todo.md"), BY_PRIORITY);

    // The view holds in the other lists.
    rig.shortcut(Shortcut::command('2'));
    rig.shot("done");
    assert_eq!(rig.app.headings(), ["P1 1", "No priority 1"]);
    assert_eq!(rig.app.shown(), ["Ship the pricing page", "Send the holiday card list"]);
    rig.shortcut(Shortcut::command('1'));

    // A click on a column heading sorts inside each priority.
    rig.click(84.0, 115.0);
    rig.click(84.0, 115.0);
    assert_eq!(rig.app.headings(), ["P0 2", "P1 2", "P2 3", "No priority 4"]);
    assert_eq!(rig.app.shown()[..4], ["P0 no date", "P0 due yesterday", "P1 due today", "P1 due in a month"]);
    // "By priority" again puts the view back in its own order.
    view_by_priority(&mut rig);
    assert_eq!(rig.app.shown(), grouped);
    // The priority heading sorts nothing here. The list is already in that order.
    rig.click(731.0, 115.0);
    assert_eq!(rig.app.shown(), grouped);

    // The search and the tags narrow the groups. An empty group goes.
    rig.shortcut(Shortcut::command('f'));
    rig.type_text("no date");
    assert_eq!(rig.app.headings(), ["P0 1", "P2 1", "No priority 2"]);
    rig.shortcut(Shortcut::command('a'));
    rig.key(Key::Backspace);

    // "Default" is one list again, the soonest due date first.
    rig.click(654.0, 28.0);
    rig.click(560.0, 66.0);
    rig.shot("default");
    assert!(rig.app.headings().is_empty());
    assert_eq!(rig.app.shown()[..3], ["P2 due three days ago", "P0 due yesterday", "None due yesterday"]);
}

#[test]
fn a_task_can_be_changed_in_the_by_priority_view() {
    let mut rig = Rig::with("view-edit", |seed| seed.write("todo.md", BY_PRIORITY));
    view_by_priority(&mut rig);
    // Row 0 is the heading "P0", rows 1 and 2 its tasks. Row 3 is "P1", row 4 "P1 due today".
    // Its priority, set to P0 from the cell: the task changes group.
    rig.click(725.0, row_y(4));
    rig.shot("priority");
    rig.click(750.0, row_y(4) + 34.0);
    rig.shot("moved");
    assert_eq!(rig.app.headings(), ["P0 3", "P1 1", "P2 3", "No priority 4"]);
    assert_eq!(rig.app.shown()[..4], ["P0 due yesterday", "P1 due today", "P0 no date", "P1 due in a month"]);
    assert_eq!(rig.app.selected_title(), Some("P1 due today"));
    assert_eq!(todo_line(&rig, 7), "- [ ] P1 due today P0 due:2026-12-28 created:2026-12-01 id:8");

    // The due date of "P0 no date", now row 3, set to today from the cell.
    rig.click(830.0, row_y(3));
    rig.click(850.0, row_y(3) + 34.0);
    assert_eq!(todo_line(&rig, 4), "- [ ] P0 no date P0 due:2026-12-28 created:2026-12-01 id:5");

    // The checkbox of the first task.
    rig.click(32.0, row_y(1));
    assert_eq!(rig.titles(md_todo::List::Done), ["P0 due yesterday"]);
    assert_eq!(rig.app.headings()[0], "P0 2");

    // The archive button of the row under the pointer. Both tasks left in P0 are due today,
    // so the older one is first.
    assert_eq!(rig.app.shown()[..2], ["P0 no date", "P1 due today"]);
    rig.ctx.input.pointer = Some((200.0, row_y(1)));
    rig.settle();
    rig.click(981.0, row_y(1));
    assert_eq!(rig.titles(md_todo::List::Archive), ["P0 no date"]);

    // Enter opens the selected task. A new title is saved from the sheet.
    rig.click(200.0, row_y(1));
    rig.key(Key::Enter);
    assert_eq!(rig.app.typed().2, Some("P1 due today"));
    rig.shortcut(Shortcut::command('a'));
    rig.type_text("Renamed");
    rig.shortcut(Shortcut::command(Key::Enter));
    assert_eq!(todo_line(&rig, 6), "- [ ] Renamed P0 due:2026-12-28 created:2026-12-01 id:8");

    // A task added from the quick add field lands in its group.
    rig.shortcut(Shortcut::command('n'));
    rig.type_text("Brand new P1");
    rig.key(Key::Enter);
    assert_eq!(rig.app.headings()[..2], ["P0 1", "P1 2"]);
}

#[test]
fn the_keyboard_steps_over_the_headings() {
    let mut rig = Rig::with("view-keys", |seed| seed.write("todo.md", BY_PRIORITY));
    view_by_priority(&mut rig);
    // The last task of P0. Down goes to the first of P1, over the heading.
    rig.click(200.0, row_y(2));
    assert_eq!(rig.app.selected_title(), Some("P0 no date"));
    rig.key(Key::Down);
    rig.shot("down");
    assert_eq!(rig.app.selected_title(), Some("P1 due today"));
    rig.key(Key::Up);
    assert_eq!(rig.app.selected_title(), Some("P0 no date"));
    // Up from the first task stays there. The heading over it takes no selection.
    rig.key(Key::Up);
    rig.key(Key::Up);
    rig.shot("top");
    assert_eq!(rig.app.selected_title(), Some("P0 due yesterday"));
    // A click on a heading selects the first task under it.
    rig.click(200.0, row_y(6));
    assert_eq!(rig.app.selected_title(), Some("P2 due three days ago"));
    // The selected task is the one the keys act on.
    rig.shortcut(Shortcut::command('d'));
    assert_eq!(rig.titles(md_todo::List::Done), ["P2 due three days ago"]);
    assert_eq!(rig.app.selected_title(), Some("P2 due in four days"));
    // Completing the only task of a group removes the group. The selection moves on to a task.
    rig.click(200.0, row_y(4));
    rig.shortcut(Shortcut::command('d'));
    rig.shortcut(Shortcut::command('d'));
    assert_eq!(rig.app.headings(), ["P0 2", "P2 2", "No priority 4"]);
    assert_eq!(rig.app.selected_title(), Some("P2 due in four days"));
}

#[test]
fn the_view_and_the_text_size_are_remembered() {
    use crate::app::{Layout, TextStep};
    let rig = Rig::new("settings");
    let file = rig.store.dir().join("app/settings");
    let open = || TodoApp::new(rig.store.clone()).without_watcher().remember_in(Some(file.clone()));
    // No file yet: the default view, and nothing is written until something changes.
    let mut app = open();
    assert!(app.headings().is_empty());
    assert_eq!(app.text_size(), 1.0);
    assert!(!file.exists());
    app.set_layout(Layout::ByPriority);
    assert_eq!(fs::read_to_string(&file).unwrap(), "view = priority\ntext = 1\n");
    // The next window opens in the same view.
    let mut app = open();
    assert_eq!(app.headings(), ["P0 1", "P1 2", "P2 1", "P3 1", "No priority 1"]);
    app.set_layout(Layout::Default);
    app.step_text_size(TextStep::Bigger);
    app.step_text_size(TextStep::Bigger);
    assert_eq!(fs::read_to_string(&file).unwrap(), "view = default\ntext = 1.25\n");
    let app = open();
    assert!(app.headings().is_empty());
    assert_eq!(app.text_size(), 1.25);
    // A file that says something else is no reason to fail.
    fs::write(&file, "view = sideways\ntext = 40\nmore = things\nno equals sign\n").unwrap();
    let app = open();
    assert!(app.headings().is_empty());
    assert_eq!(app.text_size(), 1.0);
    // One good line among bad ones still counts.
    fs::write(&file, "text = huge\nview = priority\n").unwrap();
    assert_eq!(open().headings().len(), 5);
}

#[test]
fn command_plus_and_minus_change_the_text_size() {
    let mut rig = Rig::new("text-size");
    assert_eq!(rig.ctx.zoom(), 1.0);
    // Command + is Command Shift = on the keyboard. Command = alone works too.
    rig.shortcut(Shortcut::command('=').shift());
    assert_eq!((rig.app.text_size(), rig.ctx.zoom()), (1.1, 1.1));
    rig.shortcut(Shortcut::command('='));
    rig.shot("bigger");
    assert_eq!(rig.ctx.zoom(), 1.25);
    rig.shortcut(Shortcut::command('0'));
    assert_eq!(rig.ctx.zoom(), 1.0);
    // It stops at the smallest size and at the biggest.
    for _ in 0..5 {
        rig.shortcut(Shortcut::command('-'));
    }
    rig.shot("smallest");
    assert_eq!(rig.ctx.zoom(), 0.8);
    for _ in 0..12 {
        rig.shortcut(Shortcut::command('='));
    }
    rig.shot("biggest");
    assert_eq!(rig.ctx.zoom(), 2.0);
    rig.shortcut(Shortcut::command('0'));

    // The keys work while a text field has the keyboard, and type nothing into it.
    rig.shortcut(Shortcut::command('n'));
    rig.type_text("Buy milk");
    rig.shortcut(Shortcut::command('-'));
    assert_eq!(rig.ctx.zoom(), 0.9);
    assert_eq!(rig.app.typed().0, "Buy milk");
    rig.shortcut(Shortcut::command('0'));
    // And with the edit sheet open.
    rig.click(200.0, row_y(0));
    rig.key(Key::Enter);
    rig.shortcut(Shortcut::command('='));
    assert_eq!(rig.ctx.zoom(), 1.1);
    assert_eq!(rig.app.typed().2, Some("Renew passport"));
    assert_eq!(rig.read("todo.md"), TODO);
}

#[test]
fn the_view_menu_changes_the_text_size() {
    let mut rig = Rig::new("text-menu");
    rig.click(654.0, 28.0);
    // "Text size" opens the choices beside the menu.
    rig.ctx.input.pointer = Some((560.0, 131.0));
    rig.settle();
    rig.settle();
    rig.shot("menu");
    // "Bigger".
    rig.click(726.0, 158.0);
    rig.shot("bigger");
    assert_eq!(rig.ctx.zoom(), 1.1);
}

/// The rows of the seed, from the top: "Renew passport", "Book flights for the offsite", "Call
/// the dentist", "Review Q1 roadmap draft", "Fix the flaky deploy check" and "Write the launch
/// blog post".
#[test]
fn command_and_shift_clicks_select_several_tasks() {
    let mut rig = Rig::new("select");
    rig.click(200.0, row_y(1));
    rig.command_click(200.0, row_y(3));
    rig.command_click(200.0, row_y(4));
    rig.shot("three");
    assert_eq!(rig.app.picked_titles(), ["Book flights for the offsite", "Review Q1 roadmap draft", "Fix the flaky deploy check"]);

    // A Command click on a selected task takes it out.
    rig.command_click(200.0, row_y(3));
    assert_eq!(rig.app.picked_titles(), ["Book flights for the offsite", "Fix the flaky deploy check"]);

    // A plain click selects one task again.
    rig.click(200.0, row_y(0));
    assert_eq!(rig.app.picked_titles(), ["Renew passport"]);

    // A Shift click selects every task from there.
    rig.shift_click(200.0, row_y(2));
    assert_eq!(rig.app.picked_titles(), ["Renew passport", "Book flights for the offsite", "Call the dentist"]);

    // Taken out one by one, down to none. The task the keys act on is always a selected one.
    // The first of these clicks is on the row just clicked: it does not open the task.
    rig.command_click(200.0, row_y(2));
    assert_eq!(rig.app.selected_title(), Some("Book flights for the offsite"));
    assert_eq!(rig.app.typed().2, None, "the edit sheet is not open");
    rig.command_click(200.0, row_y(1));
    assert_eq!((rig.app.picked_titles(), rig.app.selected_title()), (vec!["Renew passport"], Some("Renew passport")));
    rig.command_click(200.0, row_y(0));
    assert_eq!((rig.app.picked_titles(), rig.app.selected_title()), (vec![], None));
}

#[test]
fn a_priority_picked_on_one_of_several_tasks_is_set_on_all() {
    let mut rig = Rig::new("batch-priority");
    rig.click(200.0, row_y(1));
    rig.command_click(200.0, row_y(3));
    rig.command_click(200.0, row_y(4));
    // The priority of "Review Q1 roadmap draft", one of the three.
    rig.click(725.0, row_y(3));
    rig.shot("menu");
    // "P0", under the line that says how many tasks it is for.
    rig.click(750.0, row_y(3) + 58.0);
    rig.shot("p0");
    assert_eq!(todo_line(&rig, 1), "- [ ] Book flights for the offsite #travel #work P0 due:2026-12-28 created:2026-12-10 id:2");
    assert_eq!(todo_line(&rig, 2), "- [ ] Review Q1 roadmap draft #work P0 due:2027-01-05 created:2026-12-15 id:3");
    assert_eq!(todo_line(&rig, 5), "- [ ] Fix the flaky deploy check #work #eng P0 due:2027-02-01 created:2026-12-22 id:6");
    // The tasks that are not selected are as they were.
    assert_eq!(todo_line(&rig, 3), "- [ ] Call the dentist #personal due:2026-12-29 created:2026-12-20 id:4");
    assert_eq!(todo_line(&rig, 4), "- [ ] Write the launch blog post #work #writing P3 created:2026-12-21 id:5");

    // The three are still selected, for the next change: "No priority", at the end of the menu.
    assert_eq!(rig.app.picked_titles().len(), 3);
    rig.click(725.0, row_y(4));
    rig.click(750.0, row_y(4) + 178.0);
    assert_eq!(todo_line(&rig, 1), "- [ ] Book flights for the offsite #travel #work due:2026-12-28 created:2026-12-10 id:2");
    assert_eq!(todo_line(&rig, 2), "- [ ] Review Q1 roadmap draft #work due:2027-01-05 created:2026-12-15 id:3");
    assert_eq!(todo_line(&rig, 5), "- [ ] Fix the flaky deploy check #work #eng due:2027-02-01 created:2026-12-22 id:6");
}

#[test]
fn a_due_date_picked_on_one_of_several_tasks_is_set_on_all() {
    let mut rig = Rig::new("batch-due");
    // "Call the dentist" is due tomorrow. "Write the launch blog post" has no date.
    rig.click(200.0, row_y(2));
    rig.command_click(200.0, row_y(5));
    rig.click(830.0, row_y(5));
    rig.shot("menu");
    // "Today".
    rig.click(850.0, row_y(5) + 57.0);
    rig.shot("today");
    assert_eq!(todo_line(&rig, 3), "- [ ] Call the dentist #personal due:2026-12-28 created:2026-12-20 id:4");
    assert_eq!(todo_line(&rig, 4), "- [ ] Write the launch blog post #work #writing P3 due:2026-12-28 created:2026-12-21 id:5");
    // Both moved up the list, and both are still selected.
    assert_eq!(rig.app.shown()[..4], ["Renew passport", "Book flights for the offsite", "Write the launch blog post", "Call the dentist"]);
    assert_eq!(rig.app.picked_titles(), ["Write the launch blog post", "Call the dentist"]);

    // "No date", at the end of the menu, takes the date from both.
    rig.click(830.0, row_y(2));
    rig.click(850.0, row_y(2) + 150.0);
    assert_eq!(todo_line(&rig, 3), "- [ ] Call the dentist #personal created:2026-12-20 id:4");
    assert_eq!(todo_line(&rig, 4), "- [ ] Write the launch blog post #work #writing P3 created:2026-12-21 id:5");
}

#[test]
fn a_change_on_a_row_that_is_not_selected_is_for_that_task_alone() {
    let mut rig = Rig::new("batch-outside");
    rig.click(200.0, row_y(1));
    rig.command_click(200.0, row_y(3));
    // "Renew passport" is not one of the two. Its menu has no line about several tasks.
    rig.click(725.0, row_y(0));
    rig.shot("menu");
    rig.click(750.0, row_y(0) + 34.0);
    let line = "- [ ] Renew passport #personal P0 due:2026-12-20 created:2026-12-01 id:1 [notes](context/1-renew-passport.md)";
    assert_eq!(todo_line(&rig, 0), line);
    assert_eq!(todo_line(&rig, 2), "- [ ] Review Q1 roadmap draft #work P2 due:2027-01-05 created:2026-12-15 id:3");
    assert_eq!(rig.app.picked_titles(), ["Book flights for the offsite", "Review Q1 roadmap draft"]);

    // The checkbox of a selected task completes that task alone.
    rig.click(32.0, row_y(1));
    assert_eq!(rig.titles(md_todo::List::Done).last().unwrap(), "Book flights for the offsite");
    assert_eq!(rig.titles(md_todo::List::Todo).len(), 5);
}

#[test]
fn the_right_click_menu_is_about_every_selected_task() {
    let mut rig = Rig::new("batch-menu");
    rig.click(200.0, row_y(3));
    rig.command_click(200.0, row_y(4));
    // A right click on one of them keeps both selected.
    rig.right_click(200.0, row_y(3));
    assert_eq!(rig.app.picked_titles(), ["Review Q1 roadmap draft", "Fix the flaky deploy check"]);
    // "Due" opens the quick dates beside the menu.
    rig.ctx.input.pointer = Some((258.0, row_y(3) + 97.0));
    rig.settle();
    rig.settle();
    rig.shot("due");
    // "Today".
    rig.click(450.0, row_y(3) + 101.0);
    assert_eq!(todo_line(&rig, 2), "- [ ] Review Q1 roadmap draft #work P2 due:2026-12-28 created:2026-12-15 id:3");
    assert_eq!(todo_line(&rig, 5), "- [ ] Fix the flaky deploy check #work #eng P1 due:2026-12-28 created:2026-12-22 id:6");

    // Due today, they are rows 2 and 3 now. "Archive" moves both.
    assert_eq!(rig.app.picked_titles(), ["Fix the flaky deploy check", "Review Q1 roadmap draft"]);
    rig.right_click(200.0, row_y(2));
    rig.shot("menu");
    rig.click(258.0, row_y(2) + 125.0);
    assert_eq!(rig.titles(md_todo::List::Archive)[2..], ["Fix the flaky deploy check", "Review Q1 roadmap draft"]);
    assert_eq!(rig.titles(md_todo::List::Todo).len(), 4);

    // A right click on a task that is not selected selects it alone.
    rig.click(200.0, row_y(0));
    rig.command_click(200.0, row_y(1));
    rig.right_click(200.0, row_y(3));
    assert_eq!(rig.app.picked_titles(), ["Write the launch blog post"]);
}

#[test]
fn the_keys_complete_and_archive_every_selected_task() {
    let mut rig = Rig::new("batch-keys");
    rig.click(200.0, row_y(0));
    rig.shift_click(200.0, row_y(2));
    rig.shot("selected");
    rig.shortcut(Shortcut::command('d'));
    let done = rig.titles(md_todo::List::Done);
    assert_eq!(done[2..], ["Renew passport", "Book flights for the offsite", "Call the dentist"]);
    assert_eq!(rig.app.shown(), ["Review Q1 roadmap draft", "Fix the flaky deploy check", "Write the launch blog post"]);
    // One task is selected again: the one that took their place.
    assert_eq!(rig.app.picked_titles(), ["Review Q1 roadmap draft"]);

    rig.click(200.0, row_y(1));
    rig.command_click(200.0, row_y(2));
    rig.shortcut(Shortcut::command(Key::Backspace));
    assert_eq!(rig.titles(md_todo::List::Archive)[2..], ["Fix the flaky deploy check", "Write the launch blog post"]);
    assert_eq!(rig.titles(md_todo::List::Todo), ["Review Q1 roadmap draft"]);
}

#[test]
fn several_tasks_are_selected_across_the_headings() {
    let mut rig = Rig::with("batch-groups", |seed| seed.write("todo.md", BY_PRIORITY));
    view_by_priority(&mut rig);
    // Row 0 is the heading "P0", rows 1 and 2 its tasks. Row 3 is "P1", rows 4 and 5 its tasks.
    rig.click(200.0, row_y(2));
    rig.shift_click(200.0, row_y(5));
    rig.shot("selected");
    // The heading between them is not a task.
    assert_eq!(rig.app.picked_titles(), ["P0 no date", "P1 due today", "P1 due in a month"]);

    // Command A selects every task, and no heading.
    rig.key(Key::SelectAll);
    assert_eq!(rig.app.picked_titles().len(), 11);
    rig.click(200.0, row_y(2));
    rig.shift_click(200.0, row_y(5));

    // "P2", for all three: they change group, and stay selected.
    rig.click(725.0, row_y(4));
    rig.click(750.0, row_y(4) + 114.0);
    rig.shot("moved");
    assert_eq!(rig.app.headings(), ["P0 1", "P2 6", "No priority 4"]);
    let mut picked = rig.app.picked_titles();
    picked.sort_unstable();
    assert_eq!(picked, ["P0 no date", "P1 due in a month", "P1 due today"]);
    let todo = rig.read("todo.md");
    for line in ["P0 no date P2 ", "P1 due today P2 ", "P1 due in a month P2 "] {
        assert!(todo.contains(line), "{todo}");
    }
}

#[test]
fn what_is_picked_in_the_menu_bar_changes_the_window() {
    use crate::app::{Layout, TextStep};
    use crate::menu::Pick;

    let mut rig = Rig::with("menu-bar", |seed| seed.write("todo.md", BY_PRIORITY));
    rig.app.pretend_menu_bar();
    rig.settle();
    rig.shot("no-button");
    // The View button is not in the window: a click where it was, and where "By priority"
    // was under it, changes nothing.
    view_by_priority(&mut rig);
    assert!(rig.app.headings().is_empty());

    rig.app.pick(Pick::Layout(Layout::ByPriority));
    rig.settle();
    assert_eq!(rig.app.headings(), ["P0 2", "P1 2", "P2 3", "No priority 4"]);
    rig.app.pick(Pick::Text(TextStep::Bigger));
    rig.settle();
    assert_eq!((rig.app.text_size(), rig.ctx.zoom()), (1.1, 1.1));
    rig.app.pick(Pick::Text(TextStep::Default));
    rig.app.pick(Pick::Layout(Layout::Default));
    rig.settle();
    assert_eq!(rig.app.text_size(), 1.0);
    assert!(rig.app.headings().is_empty());
}

#[test]
fn the_menu_bar_greys_out_a_text_size_that_changes_nothing() {
    use crate::app::{TEXT_SIZES, TextStep, can_step};

    let (smallest, biggest) = (TEXT_SIZES[0], TEXT_SIZES[TEXT_SIZES.len() - 1]);
    assert!(can_step(TextStep::Bigger, 1.0) && can_step(TextStep::Smaller, 1.0) && !can_step(TextStep::Default, 1.0));
    assert!(!can_step(TextStep::Bigger, biggest) && can_step(TextStep::Default, biggest));
    assert!(!can_step(TextStep::Smaller, smallest) && can_step(TextStep::Bigger, smallest));
}
