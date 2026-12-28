//! md-todo: tasks kept as plain markdown.
//!
//! This library is the core. It reads and writes the files and knows nothing about the window.
//!
//! - [`model`]: the task type.
//! - [`format`]: one line of markdown to a task and back.
//! - [`store`]: the folder on disk and every change the app can make to it.
//! - [`check`]: finds notes files and ids that hand edits left out of step.
//! - [`view`]: the order and the search a list is shown with.

pub mod agents;
pub mod check;
pub mod format;
pub mod model;
pub mod store;
pub mod view;

pub use check::Issue;
pub use model::{Date, List, Priority, Task};
pub use store::{Error, Item, Patch, Snapshot, Stamp, Store, TaskRef};
