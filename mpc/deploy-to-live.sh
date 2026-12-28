#!/bin/bash
# Put the newest Kick Lab on an MPC whose internal drive is mounted on this Mac.
#
#   bash deploy-to-live.sh                 the newest published build (main)
#   bash deploy-to-live.sh kick-lab.zip    a zip you already have
#   DRIVE=/Volumes/Other bash deploy-to-live.sh
#
# Only "VST2 Plugins/Kick Lab - VST - Kick Lab" is replaced; the copy it replaces is saved on the Mac.
set -euo pipefail

URL="https://github.com/AdamJablonski/kick-designer/releases/download/mpc-latest/kick-lab-mpc.zip"
DRIVE="${DRIVE:-/Volumes/NVMe}"
BACKUPS="${BACKUPS:-$HOME/Documents/Kick Lab backups}"
NAME="Kick Lab - VST - Kick Lab"

die() { echo "error: $*" >&2; exit 1; }
# no ._ side files or Mac attributes on the MPC's drive
copy() { if [ "$(uname)" = Darwin ]; then COPYFILE_DISABLE=1 cp -RX "$1" "$2"; else cp -R "$1" "$2"; fi; }

[ -d "$DRIVE" ] || die "$DRIVE is not mounted. Connect the MPC so its drive shows in Finder, then run this again."
[ -w "$DRIVE" ] || die "$DRIVE is read-only."

tmp="$(mktemp -d)"
new="$DRIVE/.kick-lab-new"
old="$DRIVE/.kick-lab-old"
trap 'rm -rf "$tmp" "$new"' EXIT

zip="${1:-}"
if [ -z "$zip" ]; then
  zip="$tmp/kick-lab.zip"
  echo "Downloading the newest build..."
  curl -fL --retry 3 --progress-bar -o "$zip" "$URL" || die "could not download $URL"
fi
[ -f "$zip" ] || die "no such file: $zip"
unzip -q "$zip" -d "$tmp/unzipped" || die "that is not a zip I can open: $zip"
src="$tmp/unzipped/$NAME"
[ -f "$src/plugin.json" ] && [ -f "$src/VST/kick-lab-arm64.so" ] || die "the zip holds no Kick Lab for MPC hardware"
build="$(cat "$tmp/unzipped/BUILD.txt" 2>/dev/null || echo "not recorded")"

plugins="$DRIVE/VST2 Plugins"
dest="$plugins/$NAME"
mkdir -p "$plugins"

echo "Copying build $build to $DRIVE..."
rm -rf "$new" "$old"
copy "$src" "$new"
find "$new" -name '._*' -delete
diff -rq -x '._*' "$src" "$new" >/dev/null || die "the copy on the drive differs from the download; nothing was replaced"

if [ -d "$dest" ]; then
  backup="$BACKUPS/$(date +%Y-%m-%d-%H%M%S)"
  mkdir -p "$backup"
  copy "$dest" "$backup/$NAME"
  echo "Previous copy saved in $backup"
  mv "$dest" "$old"
fi
if ! mv "$new" "$dest"; then
  [ -d "$old" ] && mv "$old" "$dest"
  die "could not put the new copy in place"
fi
rm -rf "$old"
sync

echo "Done: build $build is on the MPC."
echo "Now eject the drive and restart the MPC so it loads the new copy."
