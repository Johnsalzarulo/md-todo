#!/bin/sh
# Redraws the pictures in docs/screenshots.
#
# They are the real window, drawn in memory on a folder of sample tasks, with a Mac window
# frame painted around it. Run this after the window changes. No screen is needed.
set -eu

cd "$(dirname "$0")/.."
cargo test --release --bin md-todo screenshots -- --ignored
ls -lh docs/screenshots
