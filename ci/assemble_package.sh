#!/usr/bin/env bash
# Assembles the installable package archive of this plugin for `paseka plugin install`
# (pasekahq/paseka#658): `<out>/side_hustle-<version>.tar.gz` with one top directory
# `side_hustle/` holding the files of `package/` and the program at
# `side_hustle/bin/paseka-plugin-side-hustle`, and `<out>/SHA256SUMS` beside it.
# The program is mode 0755, every other file 0644 and every directory 0755; the archive holds no
# symlink and no dotfile, and its entries are owned by 0:0 in name order.
#
# Usage: ci/assemble_package.sh <program binary> <out dir>
set -euo pipefail

if [ "$#" -ne 2 ]; then
    echo "usage: $0 <program binary> <out dir>" >&2
    exit 2
fi
program=$1
out=$2
root_dir=$(cd "$(dirname "$0")/.." && pwd)
name=side_hustle
binary=paseka-plugin-side-hustle

version=$(python3 -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["version"])' \
    "$root_dir/package/plugin.toml")
cargo_version=$(python3 -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["package"]["version"])' \
    "$root_dir/Cargo.toml")
if [ "$version" != "$cargo_version" ]; then
    echo "package/plugin.toml version $version is not Cargo.toml version $cargo_version" >&2
    exit 1
fi

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
top="$stage/$name"
mkdir -p "$top"
cp -R "$root_dir/package/." "$top/"
if [ -e "$top/bin" ]; then
    echo "package/ already holds bin/" >&2
    exit 1
fi
mkdir "$top/bin"
cp "$program" "$top/bin/$binary"

bad=$(find "$top" \( -type l -o -name '.*' \) -print)
if [ -n "$bad" ]; then
    echo "symlinks or dotfiles in the package:" >&2
    echo "$bad" >&2
    exit 1
fi
find "$top" -type d -exec chmod 0755 {} +
find "$top" -type f -exec chmod 0644 {} +
chmod 0755 "$top/bin/$binary"

mkdir -p "$out"
archive="$name-$version.tar.gz"
mtime=$(git -C "$root_dir" log -1 --format=%ct 2>/dev/null || date +%s)
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$mtime" \
    -C "$stage" -cf - "$name" | gzip -n -9 >"$out/$archive"
(cd "$out" && sha256sum "$archive" >SHA256SUMS)

tar -tvzf "$out/$archive"
cat "$out/SHA256SUMS"
