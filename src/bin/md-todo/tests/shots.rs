//! Draws the pictures in the README.
//!
//! `scripts/screenshots.sh` runs this. Each picture is the real window, drawn in memory on a
//! folder of sample tasks, with a Mac window frame painted around it.

use std::path::Path;

use cpui::{App, Color, Context, Key, Offscreen, Shortcut, Theme, Ui};

use super::{HEIGHT, Rig, Seed, WIDTH, row_y, write_png};

/// Pixels to the point, as on a Retina screen.
const SCALE: f32 = 2.0;

const TODO: &str = "\
# Todo

- [ ] Interview five users about onboarding drop-off #research P0 due:2027-03-15 created:2027-03-08 id:1 [notes](context/1-interview-five-users.md)
- [ ] Hand off checkout mockups to engineering #design P1 due:2027-03-16 created:2027-03-09 id:2 [notes](context/2-hand-off-checkout-mockups.md)
- [ ] Fix the flaky deploy check before it pages someone #eng P0 due:2027-03-10 created:2027-03-05 id:3
- [ ] Write the Q2 roadmap one-pager #roadmap P1 due:2027-03-19 created:2027-03-01 id:4 [notes](context/4-write-the-q2-roadmap-one-pager.md)
- [ ] Review the pricing page PR #eng P2 due:2027-03-17 created:2027-03-11 id:5
- [ ] Turn interview notes into three themes #research P2 due:2027-03-22 created:2027-03-10 id:6
- [ ] Prep the sprint demo #eng #design P2 due:2027-03-18 created:2027-03-12 id:7
- [ ] Screen two senior designer candidates #hiring P1 due:2027-03-24 created:2027-03-10 id:8
- [ ] Say no to at least one meeting #life P3 due:2027-03-15 created:2027-03-14 id:9
- [ ] Rename final_v7_REAL_final.fig #design P3 created:2027-03-02 id:10
- [ ] Settle tabs vs spaces once and for all #eng P3 created:2027-02-14 id:11
- [ ] Water the office plant before it files a complaint #life P2 due:2027-03-12 created:2027-03-01 id:12
- [ ] Update my title to Product Engineer Unicorn #life P3 created:2027-03-13 id:13
";

const DONE: &str = "\
# Done

- [x] Ship the new empty states #design #eng P1 created:2027-03-01 done:2027-03-12 id:14
- [x] Run the pricing survey #research P1 created:2027-02-20 done:2027-03-10 id:15
- [x] Merge the dark mode PR #eng P2 created:2027-03-02 done:2027-03-09 id:16
- [x] Kick off analytics with the data team #roadmap created:2027-02-25 done:2027-03-05 id:17
- [x] Survive the all-hands Q&A #life created:2027-03-03 done:2027-03-04 id:18
- [x] Stop saying \"quick sync\" #life P3 created:2027-02-01 done:2027-03-01 id:19
";

const ARCHIVE: &str = "\
# Archive

- [ ] Rewrite everything in Rust #eng P3 created:2026-11-01 archived:2027-02-01 id:20
- [x] Launch on a Friday afternoon #life created:2026-12-10 done:2026-12-11 archived:2027-01-05 id:21
- [ ] Put the roadmap on a blockchain #roadmap P3 created:2026-09-01 archived:2026-10-01 id:22
";

const INTERVIEW_NOTES: &str = "\
# Onboarding interviews

Goal: find out where new users give up, and why.

- Five calls, 30 minutes each
- Ask them to share their screen and sign up again
- Do not explain the product. Watch.
";

const HANDOFF_NOTES: &str = "\
# Checkout mockups handoff

Figma: Checkout v3, \"Ready for dev\"

- [x] Empty, loading, error states
- [x] Mobile breakpoints
- [ ] Copy reviewed by support
- [ ] Analytics events named

## 2027-03-14, research agent

Three of five interviewees quit at the shipping step. Flag it in the handoff.
";

const ROADMAP_NOTES: &str = "\
# Q2 roadmap

One page. Three bets. No more.
";

/// The window on the sample folder, on a Monday in March.
fn demo(name: &'static str, theme: Theme, more: impl FnOnce(&Seed)) -> Rig {
    let today = chrono::NaiveDate::from_ymd_opt(2027, 3, 15).unwrap();
    let mut rig = Rig::build(name, theme, SCALE, today, |seed| {
        seed.write("todo.md", TODO);
        seed.write("done.md", DONE);
        seed.write("archive.md", ARCHIVE);
        seed.write("context/1-interview-five-users.md", INTERVIEW_NOTES);
        seed.write("context/2-hand-off-checkout-mockups.md", HANDOFF_NOTES);
        seed.write("context/4-write-the-q2-roadmap-one-pager.md", ROADMAP_NOTES);
        more(seed);
    });
    // The pictures are drawn on a throwaway folder. They show the usual one.
    rig.app.show_folder_as("~/_todos");
    // As on a Mac, where the View options are in the menu bar and not in the window.
    rig.app.pretend_menu_bar();
    rig.settle();
    rig
}

/// The sample folder after some careless hand edits, for the Problems view.
fn careless(seed: &Seed) {
    // The roadmap task lost its link, so its notes belong to no task.
    let todo = TODO.replace(" id:4 [notes](context/4-write-the-q2-roadmap-one-pager.md)", " id:4");
    // A task links to notes that were never written.
    let todo = todo.replace(" id:6\n", " id:6 [notes](context/6-interview-themes.md)\n");
    // A line was copied, id and all.
    let todo = todo + "- [ ] Say no to at least two meetings #life P3 id:9\n";
    seed.write("todo.md", &todo);
    // And a file that was dropped in by hand.
    seed.write("context/launch-email-draft.md", "Subject: It is finally here\n");
}

/// The strip at the top of a Mac window. Its three buttons are painted on afterwards.
struct TitleBar {
    dark: bool,
}

/// Height of the title bar, in points.
const TITLE_BAR: f32 = 28.0;

impl TitleBar {
    fn fill(&self) -> u32 {
        if self.dark { 0x2a2a2d } else { 0xf0f0f2 }
    }
}

impl App for TitleBar {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let text = if self.dark { 0xc4c4ca } else { 0x47474c };
        ui.row().fill().center().bg(Color::hex(self.fill())).children(|ui| {
            ui.text("Todo").text_size(13).font_semibold().text_color(Color::hex(text));
        });
    }
}

/// How far a point is from the edge of a rounded box that starts at the origin. Negative
/// inside.
fn rounded_box(x: f32, y: f32, width: f32, height: f32, radius: f32) -> f32 {
    let dx = (x - width / 2.0).abs() - (width / 2.0 - radius);
    let dy = (y - height / 2.0).abs() - (height / 2.0 - radius);
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
}

/// Lays `over` on `under`, as far as `amount` from 0 to 1.
fn mix(under: u32, over: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let (a, b) = (((under >> shift) & 0xff) as f32, ((over >> shift) & 0xff) as f32);
        ((a + (b - a) * amount).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// Saves the window with a Mac frame around it: a title bar, round corners and a shadow, on
/// a clear background.
fn save(rig: &Rig, path: &Path, dark: bool) {
    let mut bar = TitleBar { dark };
    let mut bar_target = Offscreen::new(WIDTH, TITLE_BAR, SCALE).unwrap();
    let mut ctx = Context::new(if dark { Theme::dark() } else { Theme::light() });
    ctx.frame(&mut bar_target, &mut bar);
    ctx.frame(&mut bar_target, &mut bar);
    let (title, content) = (bar_target.snapshot(), rig.target.snapshot());
    assert_eq!(title.width, content.width);

    // All in pixels from here on.
    let points = |n: f32| n * SCALE;
    let (side, top, bottom) = (points(56.0), points(36.0), points(76.0));
    let (window_w, window_h) = (content.width as f32, (title.height + content.height) as f32);
    // The shadow is darkest under the window and fades from its edge on, as a blurred
    // shadow does. `depth` is how far inside the edge it still gets darker.
    let (radius, reach, depth, drop, shade) = (points(10.0), points(52.0), points(44.0), points(18.0), 0.55);
    let (width, height) = ((window_w + 2.0 * side) as u32, (window_h + top + bottom) as u32);
    let lights = [(0xff5f57, 20.0), (0xfebc2e, 40.0), (0x28c840, 60.0)];
    let (hairline, edge, edge_strength) = match dark {
        true => (0x0c0c0d, 0xffffff, 0.22),
        false => (0xd6d6da, 0x000000, 0.22),
    };

    let mut pixels = Vec::with_capacity((width * height) as usize);
    for py in 0..height {
        for px in 0..width {
            let (x, y) = (px as f32 + 0.5 - side, py as f32 + 0.5 - top);
            let distance = rounded_box(x, y, window_w, window_h, radius);
            let cover = (0.5 - distance).clamp(0.0, 1.0);
            let fall = rounded_box(x, y - drop, window_w, window_h, radius);
            let shadow = shade * ((reach - fall) / (reach + depth)).clamp(0.0, 1.0).powf(2.6);
            let alpha = cover + shadow * (1.0 - cover);
            if alpha <= 0.0 {
                pixels.push(0);
                continue;
            }
            let mut color = 0;
            if cover > 0.0 {
                let col = (x.max(0.0) as usize).min(content.width as usize - 1);
                let row = (y.max(0.0) as usize).min((title.height + content.height) as usize - 1);
                color = if row < title.height as usize {
                    let mut color = title.pixels[row * title.width as usize + col] & 0xff_ffff;
                    if row + 1 == title.height as usize {
                        color = hairline;
                    }
                    for (light, center) in lights {
                        let from_edge = (x - points(center)).hypot(y - points(TITLE_BAR / 2.0)) - points(6.0);
                        color = mix(color, light, (0.5 - from_edge).clamp(0.0, 1.0));
                    }
                    color
                } else {
                    content.pixels[(row - title.height as usize) * content.width as usize + col] & 0xff_ffff
                };
                // A hairline just inside the edge, as macOS draws around a window.
                color = mix(color, edge, edge_strength * (distance + 1.5).clamp(0.0, 1.0));
                // Where the window's edge is partly clear, the shadow below shows through.
                color = mix(0, color, cover / alpha);
            }
            pixels.push(((alpha * 255.0).round() as u32) << 24 | color);
        }
    }
    write_png(path, width, height, &pixels);
}

#[test]
#[ignore = "draws the pictures in the README"]
fn screenshots() {
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/screenshots");
    std::fs::create_dir_all(&out).unwrap();
    assert_eq!((WIDTH, HEIGHT), (1040.0, 680.0), "the pictures are laid out for this size");

    // The list, with one task selected.
    let mut rig = demo("shot-todo", Theme::light(), |_| {});
    rig.click(300.0, row_y(4));
    save(&rig, &out.join("todo.png"), false);

    // The edit sheet, with the task's notes.
    rig.key(Key::Enter);
    rig.ctx.input.pointer = None;
    rig.settle();
    save(&rig, &out.join("edit.png"), false);

    // The quick due dates, open on an overdue task, with the pointer on "1 week".
    let mut rig = demo("shot-dates", Theme::light(), |_| {});
    rig.click(835.0, row_y(1));
    rig.ctx.input.pointer = Some((850.0, row_y(1) + 90.0));
    rig.settle();
    save(&rig, &out.join("dates.png"), false);

    // One tag, after a click on "eng" in the first row.
    let mut rig = demo("shot-tags", Theme::light(), |_| {});
    rig.click(520.0, row_y(0));
    rig.ctx.input.pointer = None;
    rig.settle();
    save(&rig, &out.join("tags.png"), false);

    // The priorities, open on a P2 task, with the pointer on "P0".
    let mut rig = demo("shot-priority", Theme::light(), |_| {});
    rig.click(725.0, row_y(5));
    rig.ctx.input.pointer = Some((750.0, row_y(5) + 34.0));
    rig.settle();
    save(&rig, &out.join("priority.png"), false);

    // The By Priority view, with a task selected.
    let mut rig = demo("shot-by-priority", Theme::light(), |_| {});
    rig.app.set_layout(crate::app::Layout::ByPriority);
    rig.settle();
    rig.click(300.0, row_y(2));
    rig.ctx.input.pointer = None;
    rig.settle();
    save(&rig, &out.join("by-priority.png"), false);

    // Three tasks selected with Command clicks, and the priorities open for all of them, with
    // the pointer on "P1".
    let mut rig = demo("shot-several", Theme::light(), |_| {});
    rig.click(300.0, row_y(4));
    rig.command_click(300.0, row_y(6));
    rig.command_click(300.0, row_y(7));
    rig.click(725.0, row_y(6));
    rig.ctx.input.pointer = Some((750.0, row_y(6) + 86.0));
    rig.settle();
    save(&rig, &out.join("several.png"), false);

    // The same list in dark mode, as the window opens.
    let rig = demo("shot-dark", Theme::dark(), |_| {});
    save(&rig, &out.join("dark.png"), true);

    // Done.
    let mut rig = demo("shot-done", Theme::light(), |_| {});
    rig.shortcut(Shortcut::command('2'));
    save(&rig, &out.join("done.png"), false);

    // What hand edits can leave behind.
    let mut rig = demo("shot-problems", Theme::light(), careless);
    rig.shortcut(Shortcut::command('4'));
    save(&rig, &out.join("problems.png"), false);
}
