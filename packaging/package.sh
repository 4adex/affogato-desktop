#!/usr/bin/env bash
# Builds dist/affogato_VERSION_amd64.deb and dist/affogato-VERSION-linux-x86_64.tar.gz
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
packaging/build-ubuntu22.sh
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
umask 022

deb="$work/deb"
install -Dm755 dist/affogato-gpui "$deb/usr/bin/affogato"
install -Dm644 packaging/linux/dev.affogato.desktop.desktop -t "$deb/usr/share/applications"
install -Dm644 packaging/linux/dev.affogato.desktop.svg -t "$deb/usr/share/icons/hicolor/scalable/apps"
install -Dm644 skills/affogato/SKILL.md -t "$deb/usr/share/affogato/skills/affogato"
install -Dm644 LICENSE "$deb/usr/share/doc/affogato/copyright"
install -Dm644 licenses/* -t "$deb/usr/share/doc/affogato/licenses"
mkdir -p "$deb/DEBIAN"
cat > "$deb/DEBIAN/control" <<C
Package: affogato
Version: $version
Architecture: amd64
Maintainer: Affogato <noreply@github.com>
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1, libxcb1, libxcb-xkb1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libfontconfig1, libvulkan1
Recommends: mesa-vulkan-drivers, gnome-keyring | keepassxc | kwalletmanager
Section: utils
Priority: optional
Description: Keeps track of what you are doing, and why
 A calm board of what to work on across everything you do, with the threads,
 dates and people around each task. Data stays on this computer.
C
dpkg-deb --root-owner-group --build "$deb" "dist/affogato_${version}_amd64.deb" >/dev/null

name="affogato-$version-linux-x86_64"
mkdir "$work/$name"
install -m755 dist/affogato-gpui "$work/$name/affogato"
install -m755 packaging/linux/install.sh "$work/$name/"
install -m644 packaging/linux/dev.affogato.desktop.* LICENSE "$work/$name/"
cp -r licenses skills "$work/$name/"
tar czf "dist/$name.tar.gz" --owner=0 --group=0 -C "$work" "$name"
(cd dist && sha256sum "affogato_${version}_amd64.deb" "$name.tar.gz" | tee SHA256SUMS)
