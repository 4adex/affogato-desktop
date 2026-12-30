#!/bin/sh
# Installs Affogato for this user only, under ~/.local. Run with --remove to take it out;
# your tasks in ~/.local/share/affogato-gpui are never touched.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
base="${XDG_DATA_HOME:-$HOME/.local/share}"
bin="$HOME/.local/bin/affogato"
entry="$base/applications/dev.affogato.desktop.desktop"
icon="$base/icons/hicolor/scalable/apps/dev.affogato.desktop.svg"
if [ "${1:-}" = "--remove" ]; then
  rm -f "$bin" "$entry" "$icon"
  echo "Removed. Your tasks are still in $base/affogato-gpui."
  exit 0
fi
mkdir -p "$(dirname "$bin")" "$(dirname "$entry")" "$(dirname "$icon")"
# A new file and a rename, so a running copy isn't disturbed.
cp "$here/affogato" "$bin.new" && chmod 755 "$bin.new" && mv -f "$bin.new" "$bin"
cp "$here/dev.affogato.desktop.svg" "$icon"
sed "s|^Exec=affogato|Exec=\"$bin\"|" "$here/dev.affogato.desktop.desktop" > "$entry"
echo "Installed. Open Affogato from your app launcher, or run: $bin"
missing=$(ldd "$bin" | sed -n "s/^[[:space:]]*\([^ ]*\) => not found.*/\1/p" | tr "\n" " ")
[ -z "$missing" ] || echo "Affogato also needs these libraries from your distribution: $missing"
case ":$PATH:" in *":$HOME/.local/bin:"*) ;; *) echo "Add ~/.local/bin to your PATH to use the affogato command." ;; esac
