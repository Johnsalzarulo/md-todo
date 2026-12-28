#!/bin/sh
# Builds Todo.app, a Mac app you can keep in the Dock.
#
#   scripts/bundle.sh            builds target/Todo.app
#   scripts/bundle.sh install    also copies it to /Applications
#
# The app opens ~/_todos. It is the same program as target/release/md-todo.
set -eu

cd "$(dirname "$0")/.."
cargo build --release --bin md-todo

app="target/Todo.app"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/md-todo "$app/Contents/MacOS/md-todo"
if [ -f assets/Todo.icns ]; then
    cp assets/Todo.icns "$app/Contents/Resources/Todo.icns"
fi

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Todo</string>
    <key>CFBundleDisplayName</key>
    <string>Todo</string>
    <key>CFBundleIdentifier</key>
    <string>local.md-todo</string>
    <key>CFBundleExecutable</key>
    <string>md-todo</string>
    <key>CFBundleIconFile</key>
    <string>Todo</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.productivity</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
PLIST

# Signed for this Mac only, so macOS runs it without asking.
codesign --force --sign - "$app" >/dev/null 2>&1 || true

echo "Built $app"
if [ "${1:-}" = "install" ]; then
    rm -rf /Applications/Todo.app
    cp -R "$app" /Applications/Todo.app
    echo "Copied to /Applications/Todo.app"
fi
