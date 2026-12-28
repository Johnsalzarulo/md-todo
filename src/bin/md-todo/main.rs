//! The md-todo window.
//!
//! `md-todo` opens the folder `~/_todos`. `md-todo --dir PATH` opens another folder, and so
//! does the `MD_TODO_DIR` environment variable.

mod app;
mod menu;
mod settings;
#[cfg(test)]
mod tests;
mod watch;

use std::path::PathBuf;
use std::process::ExitCode;

use cpui::Options;
use md_todo::Store;

fn main() -> ExitCode {
    let mut dir: Option<PathBuf> = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--dir" {
            dir = args.next().map(PathBuf::from);
        } else if arg == "--help" || arg == "-h" {
            println!("Usage: md-todo [--dir PATH]\n\nOpens the todo folder in a window. The folder is ~/_todos unless --dir or MD_TODO_DIR names another.");
            return ExitCode::SUCCESS;
        }
        // Anything else is ignored: macOS passes its own arguments to apps it starts.
    }
    let dir = dir.unwrap_or_else(md_todo::store::default_dir);
    let store = match Store::open(&dir) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("md-todo: {e}");
            return ExitCode::FAILURE;
        }
    };
    let app = app::TodoApp::new(store).remember_in(settings::default_file()).with_menu_bar();
    // The saved text size from the first frame on.
    let options = Options::new("Todo").size(1040.0, 680.0).min_size(760.0, 420.0).zoom(app.text_size());
    match cpui::run(options, app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("md-todo: {e}");
            ExitCode::FAILURE
        }
    }
}
