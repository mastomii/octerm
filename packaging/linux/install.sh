#!/bin/sh
# Installs Octerm for the current user: the program in ~/.local/bin, plus a menu entry and an
# icon. Run it from the unpacked folder: ./install.sh   Remove with: ./install.sh --uninstall
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bin="$HOME/.local/bin"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
icons="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/512x512/apps"
if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$bin/octerm" "$apps/octerm.desktop" "$icons/octerm.png"
  echo "Octerm removed. Your data stays in ${XDG_DATA_HOME:-$HOME/.local/share}/octerm."
  exit 0
fi
mkdir -p "$bin" "$apps" "$icons"
install -m 755 "$here/octerm" "$bin/octerm"
install -m 644 "$here/octerm.png" "$icons/octerm.png"
sed "s|^Exec=.*|Exec=$bin/octerm|" "$here/octerm.desktop" > "$apps/octerm.desktop"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$apps" || true
echo "Octerm installed to $bin/octerm and added to the applications menu."
