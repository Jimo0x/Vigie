#!/bin/sh
# Installs or removes Vigie on any distribution, from the release archive or
# after `cargo build --release`.
#
#   ./install.sh                    for this user, in ~/.local
#   sudo PREFIX=/usr/local ./install.sh
#   ./install.sh --uninstall        with the same PREFIX
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=${DESTDIR:-}${PREFIX:-$HOME/.local}
desktop=$root/share/applications/vigie.desktop
doc=$root/share/doc/vigie
icon=$root/share/icons/hicolor/scalable/apps/vigie.svg

if [ "${1:-}" = --uninstall ]; then
  rm -f "$root/bin/vigie" "$desktop" "$icon" "$doc/LICENSE" "$doc/THIRD-PARTY-NOTICES.txt"
  echo "Vigie: removed from / retiré de $root"
  exit
fi

program=$here/vigie
[ -f "$program" ] || program=$here/../target/release/vigie
[ -f "$program" ] || { echo "vigie: cargo build --release" >&2; exit 1; }

install -Dm755 "$program" "$root/bin/vigie"
install -Dm644 "$here/vigie.desktop" "$desktop"
install -Dm644 "$here/vigie.svg" "$icon"
# Beside this script in the archive, in the folders above it in the sources.
license=$here/LICENSE notices=$here/THIRD-PARTY-NOTICES.txt
[ -f "$license" ] || license=$here/../../LICENSE
[ -f "$notices" ] || notices=$here/../THIRD-PARTY-NOTICES.txt
install -Dm644 "$license" "$doc/LICENSE"
install -Dm644 "$notices" "$doc/THIRD-PARTY-NOTICES.txt"
echo "Vigie: installed in / installé dans $root"
