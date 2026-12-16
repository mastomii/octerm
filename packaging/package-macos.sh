#!/usr/bin/env bash
# Builds the macOS downloads into dist/, on a Mac (Apple silicon or Intel):
#   octerm-<version>-macos-universal.dmg   Octerm.app for both Apple silicon and Intel
#   octerm-<version>-macos-universal.zip   the same app, zipped
# The app is signed ad hoc, not with a Developer ID, so on first launch macOS asks the user
# to open it from the context menu (or System Settings > Privacy & Security > Open Anyway).
# Usage: packaging/package-macos.sh
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
export MACOSX_DEPLOYMENT_TARGET=11.0
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --locked --target aarch64-apple-darwin
cargo build --release --locked --target x86_64-apple-darwin

dist=dist
app="$dist/Octerm.app"
mkdir -p "$dist"
rm -rf "$app" "$dist"/octerm-*-macos-*
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/octerm" \
  target/aarch64-apple-darwin/release/octerm \
  target/x86_64-apple-darwin/release/octerm
lipo -info "$app/Contents/MacOS/octerm"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
cp assets/octerm.icns "$app/Contents/Resources/octerm.icns"
cp LICENSE "$app/Contents/Resources/LICENSE.txt"
cp assets/fonts/LICENSES.txt "$app/Contents/Resources/FONT-LICENSES.txt"
codesign --force --sign - "$app"
codesign --verify --verbose "$app"

# Disk image: the app and a link to /Applications to drag it onto.
stage=$(mktemp -d)
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -volname "Octerm $version" -srcfolder "$stage" -ov -format UDZO "$dist/octerm-$version-macos-universal.dmg"
rm -rf "$stage"
(cd "$dist" && ditto -c -k --keepParent Octerm.app "octerm-$version-macos-universal.zip")
ls -l "$dist"
