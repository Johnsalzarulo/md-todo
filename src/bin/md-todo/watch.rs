//! Notices when the todo files change on disk, so the window can show what an editor, the
//! `todo` tool, or an agent just wrote.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cpui::Waker;
use md_todo::store::Stamp;
use md_todo::Store;

/// How often the files are looked at. A look reads four file sizes and times, nothing more.
const EVERY: Duration = Duration::from_millis(150);

/// Starts a thread that sets `changed` and wakes the window when the files differ from
/// `last`, or when the day changes, which moves tasks into overdue.
///
/// A change is passed on once the files have been still for one look. A save made in
/// several steps is then read once, when it is whole.
pub fn start(store: Store, mut last: Stamp, waker: Waker, changed: Arc<AtomicBool>) {
    let mut day = store.today();
    let mut seen = last.clone();
    let watch = move || loop {
        std::thread::sleep(EVERY);
        let (stamp, today) = (store.stamp(), store.today());
        let still = stamp == seen;
        seen = stamp.clone();
        if (still && stamp != last) || today != day {
            last = stamp;
            day = today;
            changed.store(true, Ordering::Relaxed);
            waker.wake();
        }
    };
    // Without the thread the window still works. It only stops noticing outside changes,
    // and Command R reads the files again.
    let _ = std::thread::Builder::new().name("watch".into()).spawn(watch);
}
