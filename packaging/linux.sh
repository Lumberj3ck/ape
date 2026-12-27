#!/bin/bash
# Builds the downloads for Linux: target/linux/ape-<version>-linux-x86_64.tar.gz and .deb
#
# They run on systems with the same glibc as here or a newer one, so releases are built on an old
# system, see .github/workflows/release.yml.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
target=x86_64-unknown-linux-gnu
out=$root/target/linux
name=ape-$version-linux-x86_64
rm -rf "$out" && mkdir -p "$out/$name" "$out/deb/DEBIAN"

# Without the folders of whoever builds it.
export RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}/registry/src= --remap-path-prefix=$root=ape"
cargo build --release --locked -p ape --target $target
program=$root/target/$target/release/ape
python3 packaging/notices.py ape $target "$out/THIRD-PARTY.txt"

cp "$program" packaging/ape.desktop LICENSE CHANGELOG.md "$out/THIRD-PARTY.txt" "$out/$name"
cp docs/images/logo.svg "$out/$name/ape.svg"
cat > "$out/$name/README.txt" <<END
Ape $version, https://github.com/Lumberj3ck/ape

Run ./ape, or ./ape FOLDER for a folder with notes. To have it in the menu of applications:

  install -D ape ~/.local/bin/ape
  install -Dm644 ape.svg ~/.local/share/icons/hicolor/scalable/apps/ape.svg
  install -Dm644 ape.desktop ~/.local/share/applications/ape.desktop

~/.local/bin must be in PATH for that; many systems need a new login after it was created.
END
tar -C "$out" --owner=0 --group=0 -czf "$out/$name.tar.gz" "$name"

deb=$out/deb
glibc=$(objdump -T "$program" | grep -v ' w ' | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)
install -D "$program" "$deb/usr/bin/ape"
install -Dm644 packaging/ape.desktop "$deb/usr/share/applications/ape.desktop"
install -Dm644 docs/images/logo.svg "$deb/usr/share/icons/hicolor/scalable/apps/ape.svg"
install -Dm644 crates/ape-app/icon.png "$deb/usr/share/icons/hicolor/128x128/apps/ape.png"
mkdir -p "$deb/usr/share/doc/ape-notes"
cat LICENSE <(echo) "$out/THIRD-PARTY.txt" > "$deb/usr/share/doc/ape-notes/copyright"
cat > "$deb/DEBIAN/control" <<END
Package: ape-notes
Version: $version
Architecture: amd64
Maintainer: Lumberj3ck <Lumberj3ck@users.noreply.github.com>
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Depends: libc6 (>= ${glibc#GLIBC_}), libgcc-s1, libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libwayland-client0, libwayland-egl1
Recommends: xdg-utils
Suggests: git
Section: editors
Priority: optional
Homepage: https://github.com/Lumberj3ck/ape
Description: Notes as Markdown files
 Opens folders of Markdown notes, such as Obsidian vaults, with links, a graph,
 bases, canvases, tasks and sync. Not made by or connected with Obsidian.
END
dpkg-deb --root-owner-group --build "$deb" "$out/$name.deb" >/dev/null
rm -r "$deb"
echo "needs $glibc"
ls -lh "$out"/*.tar.gz "$out"/*.deb
