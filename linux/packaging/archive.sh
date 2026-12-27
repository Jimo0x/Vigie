#!/bin/sh
# After `cargo build --release`: packs target/release/vigie as target/vigie-<version>-linux-<machine>.tar.gz.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
name=vigie-$version-linux-$(uname -m)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/$name"
cp target/release/vigie packaging/install.sh packaging/vigie.desktop packaging/vigie.svg ../LICENSE README.md THIRD-PARTY-NOTICES.txt "$work/$name"
tar -C "$work" --owner=0 --group=0 -czf "target/$name.tar.gz" "$name"
echo "target/$name.tar.gz"
